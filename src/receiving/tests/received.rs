use std::sync::Arc;
use std::time::Duration;

use gpui::{TestAppContext, VisualTestContext};
use network::events::Receiver as Heard;
use peers::{Paired, Sender};

use super::*;
use crate::receiving::Receiving;
use crate::receiving::tests::{
    app, ask, at, load_of, meanwhile, next_event, paired, source_of, windows,
};
use crate::testing::{self, wait_until};

/// Connected to the receiver as `paired`, called `name`.
fn connect(cx: &mut VisualTestContext, paired: &Paired, name: &str) -> (Arc<Sender>, Heard<Event>) {
    let (paired, name, at) = (paired.clone(), name.to_owned(), at(cx));
    let (sender, events) =
        meanwhile(cx, move || Sender::connect(&[at], &paired, &name, "1.0")).expect("connected");
    (Arc::new(sender), events)
}

/// The fixture `name` loaded by `sender`, labeled `title`, cast from its
/// block whose casts are `cast`: what plays it.
fn load(
    cx: &mut VisualTestContext,
    sender: &Arc<Sender>,
    name: &str,
    title: &str,
    cast: &str,
) -> Source {
    let load = Load {
        title: title.into(),
        cast: cast.into(),
        ..load_of(name)
    };
    let source = source_of(&load.url);
    ask(cx, sender, move |sender| sender.load(&load)).expect("loaded");
    source
}

/// The block playing `source`, once it has opened, and its window: ticked,
/// as its window ticks it, so it has said so.
fn playing(cx: &mut VisualTestContext, source: &Source) -> (PlayerWindowHandle, Entity<Block>) {
    let mut got = None;
    wait_until(cx, |cx| {
        got = cx.update(|cx| {
            cx.windows()
                .into_iter()
                .filter_map(PlayerWindowHandle::of)
                .find_map(|window| {
                    let blocks = window.read(cx).ok()?.players();
                    let block = blocks.into_iter().find(|block| {
                        let player = block.read(cx).player();
                        player.source() == source && player.info().is_some()
                    })?;
                    Some((window, block))
                })
        });
        got.is_some()
    });
    testing::caught_up(cx, Duration::ZERO);
    got.unwrap()
}

/// What `window` is labeled, and its title.
fn named(cx: &mut TestAppContext, window: PlayerWindowHandle) -> (Option<String>, String) {
    cx.update(|cx| {
        let player_window = window.read(cx).unwrap();
        let label = player_window.label().map(str::to_owned);
        (label, player_window.title(cx).to_string())
    })
}

/// How many blocks `window` has.
fn blocks(cx: &mut TestAppContext, window: PlayerWindowHandle) -> usize {
    cx.update(|cx| window.read(cx).unwrap().players().len())
}

#[test]
fn a_subtitle_file_is_kept_by_the_name_its_url_ends_in_and_no_other_path() {
    let name = |url: &str| {
        kept_as(url)
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned()
    };
    assert_eq!(name("http://a/b/Film.en.srt?token=1#x"), "Film.en.srt");
    assert_eq!(name("http://a/..%2F..%2Fetc%2Fpasswd"), "2F..2Fetc2Fpasswd");
    assert_eq!(name("http://a/"), "subtitles.srt");
    assert_eq!(name("http://a/..."), "subtitles.srt");
    assert_eq!(name("http://a/ü.srt"), "srt");
    let kept = kept_as("http://a/../../x.srt");
    let folder = std::env::temp_dir().join("plays-received");
    assert!(kept.starts_with(&folder), "{}", kept.display());
    assert_eq!(kept.parent().unwrap().parent().unwrap(), folder);
    assert_ne!(
        kept_as("http://a/x.srt").parent(),
        kept_as("http://a/x.srt").parent()
    );
}

#[gpui::test]
fn a_sender_blocks_next_file_plays_in_its_block_here_and_no_window_opens(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let paired = paired(&mut cx);
    let (first, _events) = connect(&mut cx, &paired, "Den");
    let clip = load(&mut cx, &first, "clip.mp4", "Holiday", "a block");
    let (window, block) = playing(&mut cx, &clip);
    let open = windows(&mut cx);

    // The block's link lets go, with no Stop, and the next one connects.
    drop(first);
    let (next, _events) = connect(&mut cx, &paired, "Den");
    let subs = load(&mut cx, &next, "clip-subs.mkv", "Holiday", "a block");
    assert_eq!(playing(&mut cx, &subs), (window, block.clone()));
    assert_eq!(windows(&mut cx), open, "no window opens");
    assert_eq!(blocks(&mut cx, window), 1);
    // Paused, as it was asked.
    assert!(!block.read_with(&cx, |block, _| block.is_playing()));
    ask(&mut cx, &next, |sender| sender.play()).unwrap();
    assert!(block.read_with(&cx, |block, _| block.is_playing()));
}

#[gpui::test]
fn a_block_another_connection_of_its_sender_plays_in_is_no_longer_the_firsts(
    cx: &mut TestAppContext,
) {
    let (_, mut cx) = app(cx, true);
    let paired = paired(&mut cx);
    let (first, events) = connect(&mut cx, &paired, "Den");
    let clip = load(&mut cx, &first, "clip.mp4", "Holiday", "a block");
    let (_, block) = playing(&mut cx, &clip);

    let (next, _events) = connect(&mut cx, &paired, "Den");
    let subs = load(&mut cx, &next, "clip-subs.mkv", "Holiday", "a block");
    // It's the next connection's to drive, not the first's.
    assert!(ask(&mut cx, &first, |sender| sender.play()).is_err());
    let (event, _) = next_event(&mut cx, events);
    assert_eq!(event, Event::Replaced);
    assert_eq!(playing(&mut cx, &subs).1, block);
    assert!(!block.read_with(&cx, |block, _| block.is_playing()));
    ask(&mut cx, &next, |sender| sender.play()).unwrap();
    assert!(block.read_with(&cx, |block, _| block.is_playing()));
}

#[gpui::test]
fn the_blocks_of_one_sender_play_in_its_window_each_driven_by_its_own(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let before = windows(&mut cx);
    let paired = paired(&mut cx);
    let (one, _events) = connect(&mut cx, &paired, "Den");
    let (two, _events) = connect(&mut cx, &paired, "Den");
    let (three, _events) = connect(&mut cx, &paired, "Den");
    let first = load(&mut cx, &one, "clip.mp4", "One", "a block");
    let second = load(&mut cx, &two, "clip.mp4", "Two", "another block");
    // One that says no block plays in a block of its own.
    let third = load(&mut cx, &three, "clip.mp4", "Three", "");
    let (window, first) = playing(&mut cx, &first);
    let (again, second) = playing(&mut cx, &second);
    let (once_more, third) = playing(&mut cx, &third);
    assert_eq!((again, once_more), (window, window));
    let opened: Vec<_> = (windows(&mut cx).into_iter())
        .filter(|window| !before.contains(window))
        .collect();
    assert_eq!(opened, [window]);
    assert_eq!(blocks(&mut cx, window), 3);
    assert_ne!(first, second);
    assert_ne!(second, third);

    ask(&mut cx, &two, |sender| sender.play()).unwrap();
    ask(&mut cx, &one, |sender| sender.seek(1.0)).unwrap();
    first.read_with(&cx, |block, _| {
        assert!(!block.is_playing());
        assert!((block.position() - 1.0).abs() < 0.1, "{}", block.position());
    });
    assert!(second.read_with(&cx, |block, _| block.is_playing()));
    third.read_with(&cx, |block, _| {
        assert!(!block.is_playing());
        assert!(block.position() < 0.1, "{}", block.position());
    });

    // Stop closes its block alone.
    let one = Arc::try_unwrap(one).ok().expect("one sender");
    meanwhile(&mut cx, move || one.stop());
    wait_until(&mut cx, |cx| blocks(cx, window) == 2);
    assert!(windows(&mut cx).contains(&window));
    assert!(second.read_with(&cx, |block, _| block.is_playing()));
}

#[gpui::test]
fn a_senders_window_is_named_after_it_and_follows_its_name(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let den = paired(&mut cx);
    let (from_den, _events) = connect(&mut cx, &den, "Den");
    let clip = load(&mut cx, &from_den, "clip.mp4", "Holiday", "a block");
    let (window, _) = playing(&mut cx, &clip);
    assert_eq!(named(&mut cx, window), (Some("Den".into()), "Den".into()));

    let (_renamed, _events) = connect(&mut cx, &den, "Living room");
    let living_room = (Some("Living room".into()), "Living room".into());
    wait_until(&mut cx, |cx| named(cx, window) == living_room);

    // Named otherwise here, it keeps that name.
    cx.update(|_, cx| {
        window
            .update(cx, |player_window, window, cx| {
                player_window.set_label("Mine", window, cx)
            })
            .unwrap()
            .unwrap();
    });
    let (_kitchen, _events) = connect(&mut cx, &den, "Kitchen");
    let id = den.id.clone();
    let kitchen = vec![(id, "Kitchen".to_owned())];
    wait_until(&mut cx, |cx| {
        cx.update(|cx| Receiving::senders(cx)) == kitchen
    });
    assert_eq!(named(&mut cx, window), (Some("Mine".into()), "Mine".into()));

    // Another Plays called as a window is gets a number.
    let other = paired(&mut cx);
    let (attic, _events) = connect(&mut cx, &other, "Mine");
    let clip = load(&mut cx, &attic, "clip-subs.mkv", "Holiday", "a block");
    let (its, _) = playing(&mut cx, &clip);
    assert_eq!(
        named(&mut cx, its),
        (Some("Mine 2".into()), "Mine 2".into())
    );
}

#[gpui::test]
fn a_load_for_a_block_closed_here_plays_in_a_new_block(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let paired = paired(&mut cx);
    let (first, events) = connect(&mut cx, &paired, "Den");
    let (other, _events) = connect(&mut cx, &paired, "Den");
    let clip = load(&mut cx, &first, "clip.mp4", "Holiday", "a block");
    let (window, block) = playing(&mut cx, &clip);
    // Another of its blocks keeps the window open.
    let kept = load(&mut cx, &other, "clip.mp4", "Kept", "another block");
    playing(&mut cx, &kept);
    // Let go of here first, so it goes as it's closed.
    let (id, closed) = (block.entity_id(), block.downgrade());
    drop(block);
    cx.update(|_, cx| {
        window
            .update(cx, |player_window, _, cx| player_window.close(id, cx))
            .unwrap();
    });
    let (event, _) = next_event(&mut cx, events);
    assert_eq!(event, Event::Stopped);

    let (next, _events) = connect(&mut cx, &paired, "Den");
    let subs = load(&mut cx, &next, "clip-subs.mkv", "Holiday", "a block");
    let (again, block) = playing(&mut cx, &subs);
    assert_eq!(again, window);
    assert!(closed.upgrade().is_none_or(|closed| closed != block));
    assert_eq!(blocks(&mut cx, window), 2);
}

#[gpui::test]
fn two_senders_play_in_two_windows_and_neither_reaches_the_others_blocks(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let before = windows(&mut cx);
    let den = paired(&mut cx);
    let attic = paired(&mut cx);
    assert_ne!(den.id, attic.id);
    let (from_den, _events) = connect(&mut cx, &den, "Den");
    let (from_attic, _events) = connect(&mut cx, &attic, "Attic");
    let clip = load(&mut cx, &from_den, "clip.mp4", "Holiday", "a block");
    let (dens, its) = playing(&mut cx, &clip);
    // The same id from another Plays is its own block.
    let subs = load(&mut cx, &from_attic, "clip-subs.mkv", "Holiday", "a block");
    let (attics, theirs) = playing(&mut cx, &subs);
    assert_ne!(dens, attics);
    assert_ne!(its, theirs);
    let opened = windows(&mut cx).len() - before.len();
    assert_eq!(opened, 2);
    assert_eq!(named(&mut cx, dens).0.as_deref(), Some("Den"));
    assert_eq!(named(&mut cx, attics).0.as_deref(), Some("Attic"));
    assert_eq!(
        its.read_with(&cx, |block, _| block.player().source().clone()),
        clip
    );
    assert_eq!((blocks(&mut cx, dens), blocks(&mut cx, attics)), (1, 1));

    ask(&mut cx, &from_attic, |sender| sender.seek(1.0)).unwrap();
    assert!(its.read_with(&cx, |block, _| block.position() < 0.1));
    assert!(theirs.read_with(&cx, |block, _| (block.position() - 1.0).abs() < 0.1));
}
