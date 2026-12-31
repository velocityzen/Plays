use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{TestAppContext, VisualTestContext};
use network::events::Receiver as Heard;
use peers::{Paired, Sender};

use super::*;
use crate::receiving::Receiving;
use crate::receiving::tests::{
    app, ask, at, load_of, meanwhile, next_event, paired, source_of, turn, windows,
};
use crate::settings::{Save, Settings};
use crate::testing::{self, wait_until};
use media::testing::http;
use media::testing::made::in_own_folder;

/// Connected to the receiver as `paired`, called `name`.
pub(super) fn connect(
    cx: &mut VisualTestContext,
    paired: &Paired,
    name: &str,
) -> (Arc<Mutex<Sender>>, Heard<Event>) {
    let (paired, name, at) = (paired.clone(), name.to_owned(), at(cx));
    let (sender, events) =
        meanwhile(cx, move || Sender::connect(&[at], &paired, &name, "1.0")).expect("connected");
    (Arc::new(Mutex::new(sender)), events)
}

/// The fixture `name` loaded by `sender`, labeled `title`, cast from its
/// block whose casts are `cast`: what plays it.
fn load(
    cx: &mut VisualTestContext,
    sender: &Arc<Mutex<Sender>>,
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
pub(super) fn playing(
    cx: &mut VisualTestContext,
    source: &Source,
) -> (PlayerWindowHandle, Entity<Block>) {
    let mut got = None;
    wait_until(cx, |cx| {
        got = cx.update(|cx| {
            cx.windows()
                .into_iter()
                .filter_map(PlayerWindowHandle::of)
                .find_map(|window| {
                    let blocks = window.read(cx).ok()?.all_blocks();
                    let block = blocks.into_iter().find(|block| {
                        let player = block.read(cx).player();
                        player.source() == source && player.info().is_some()
                    })?;
                    Some((window, block))
                })
        });
        got.is_some()
    });
    testing::wait_until_caught_up(cx, Duration::ZERO);
    got.unwrap()
}

/// What `window` is labeled, and its title.
pub(super) fn named(
    cx: &mut TestAppContext,
    window: PlayerWindowHandle,
) -> (Option<String>, String) {
    cx.update(|cx| {
        let player_window = window.read(cx).unwrap();
        let label = player_window.label().map(str::to_owned);
        (label, player_window.title(cx).to_string())
    })
}

/// How many blocks `window` has.
fn blocks(cx: &mut TestAppContext, window: PlayerWindowHandle) -> usize {
    cx.update(|cx| window.read(cx).unwrap().all_blocks().len())
}

/// The casts of the connections made from now on, as each is made.
pub(super) fn casts_made(cx: &mut VisualTestContext) -> Rc<RefCell<Vec<WeakEntity<ReceivedCast>>>> {
    let made = Rc::new(RefCell::new(Vec::new()));
    let noted = made.clone();
    cx.update(|_, cx| {
        let made =
            move |_: &mut ReceivedCast, _: Option<&mut gpui::Window>, cx: &mut Context<_>| {
                noted.borrow_mut().push(cx.weak_entity());
            };
        cx.observe_new(made).detach();
    });
    made
}

/// The cast that plays in `block`, as it was placed there.
fn cast_in(cx: &mut VisualTestContext, block: &Entity<Block>) -> Entity<ReceivedCast> {
    cx.update(|_, cx| {
        let placed = cx.global::<Placed>();
        let mut casts = placed.blocks.values();
        let (_, cast) = casts.find(|(played, _)| played.upgrade().as_ref() == Some(block))?;
        cast.upgrade()
    })
    .expect("a cast plays in it")
}

/// A copy of the fixture's subtitles where a fetch of `url` writes it,
/// and what's wanted of it.
fn fetched_copy(url: &str) -> (PathBuf, Wanted) {
    let path = kept_as(url);
    made(&path).unwrap();
    std::fs::copy(crate::testing::fixture("clip.srt"), &path).unwrap();
    let wanted = Wanted::File {
        path: path.clone(),
        stream: 0,
        forced: false,
        class: None,
    };
    (path, wanted)
}

/// The subtitle file `block` shows, once it shows one.
fn shown(cx: &mut VisualTestContext, block: &Entity<Block>) -> PathBuf {
    let mut shown = None;
    wait_until(cx, |cx| {
        shown = block.read_with(cx, |block, _| {
            let info = block.player().info()?;
            let index = info.subtitle_track?;
            let track = info
                .tracks(TrackKind::Subtitle)
                .find(|t| t.index == index)?;
            Some(track.file.as_ref()?.path.clone())
        });
        shown.is_some()
    });
    shown.unwrap()
}

/// The subtitle files `block` lists.
fn listed(cx: &mut VisualTestContext, block: &Entity<Block>) -> Vec<PathBuf> {
    block.read_with(cx, |block, _| {
        let Some(info) = block.player().info() else {
            return Vec::new();
        };
        let files = info
            .tracks(TrackKind::Subtitle)
            .filter_map(|t| t.file.as_ref());
        files.map(|file| file.path.clone()).collect()
    })
}

/// The folders of subtitles kept for the blocks here.
fn kept_folders(cx: &mut VisualTestContext) -> Vec<PathBuf> {
    cx.update(|_, cx| {
        let fetched = cx.try_global::<Fetched>();
        fetched.map_or(Vec::new(), |fetched| {
            fetched.0.values().flatten().cloned().collect()
        })
    })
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
    assert_eq!(
        kept.parent().unwrap().parent().unwrap(),
        std::env::temp_dir()
    );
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

/// What's cast here is shown as the sender says where its own tags say
/// nothing, and as its tags do where they do; and the next file played in
/// its block as its own do alone.
#[gpui::test]
fn a_cast_song_is_shown_by_its_tags_or_else_as_its_sender_says(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let paired = paired(&mut cx);
    let (sender, _events) = connect(&mut cx, &paired, "Den");
    let shown = |cx: &mut VisualTestContext, name: &str| {
        let load = Load {
            title: "America".into(),
            artist: Some("Simon & Garfunkel".into()),
            album: Some("Bookends".into()),
            album_artist: Some("Everyone".into()),
            cast: "a block".into(),
            ..load_of(name)
        };
        let source = source_of(&load.url);
        ask(cx, &sender, move |sender| sender.load(&load)).expect("loaded");
        let (_, block) = playing(cx, &source);
        (tags_of(cx, &block), block)
    };
    let (untagged, _) = shown(&mut cx, "tone.m4a");
    let sent = Tags {
        artist: Some("Simon & Garfunkel".into()),
        album: Some("Bookends".into()),
        album_artist: Some("Everyone".into()),
        ..Tags::titled("America")
    };
    assert_eq!(untagged, sent);
    let (tagged, block) = shown(&mut cx, "tune.flac");
    let own = Tags {
        artist: Some("Plays".into()),
        album: Some("Fixtures".into()),
        album_artist: Some("Various Artists".into()),
        ..Tags::titled("Tone")
    };
    assert_eq!(tagged, own);

    let next = testing::fixture("tone.m4a");
    block.update(&mut cx, |block, cx| block.play_instead(next.clone(), cx));
    playing(&mut cx, &Source::File(next));
    assert_eq!(tags_of(&mut cx, &block), Tags::default());
}

/// What's cast here with a cover shows it, and the next file played in its
/// block shows none of it.
#[gpui::test]
fn a_cast_song_shows_the_cover_its_sender_sends(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let paired = paired(&mut cx);
    let (sender, _events) = connect(&mut cx, &paired, "Den");
    let picture = testing::fixture("tone.m4a");
    let tiff = std::fs::read(media::testing::root().join("resources/macos/dmg-background.tiff"));
    let picture = in_own_folder(&picture, "cast-cover-sent", &[("sent.tiff", tiff.unwrap())]);
    let at = http::serve(picture.parent().unwrap().to_owned(), None);
    let load = Load {
        cover: Some(peers::Cover {
            url: format!("http://{at}/sent.tiff"),
            certificate: None,
        }),
        cast: "a block".into(),
        ..load_of("tone.m4a")
    };
    let source = source_of(&load.url);
    ask(&mut cx, &sender, move |sender| sender.load(&load)).expect("loaded");
    let (_, block) = playing(&mut cx, &source);
    let cover = |cx: &mut VisualTestContext| {
        wait_until(cx, |cx| {
            block.read_with(cx, |block, _| block.player().cover_known())
        });
        block.read_with(cx, |block, _| {
            block.cover().map(|cover| cover.size(0).width.0)
        })
    };
    assert_eq!(cover(&mut cx), Some(640));

    let bare = load_of("tone.m4a");
    let next = Load {
        cast: "a block".into(),
        ..bare
    };
    let source = source_of(&next.url);
    ask(&mut cx, &sender, move |sender| sender.load(&next)).expect("loaded");
    playing(&mut cx, &source);
    assert_eq!(cover(&mut cx), None);
}

/// What `block` shows of what it plays.
fn tags_of(cx: &mut VisualTestContext, block: &Entity<Block>) -> Tags {
    block.read_with(cx, |block, _| block.tags(&block.player().info().unwrap()))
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
fn a_block_another_connection_casts_the_same_file_to_again_is_no_longer_the_firsts(
    cx: &mut TestAppContext,
) {
    let (_, mut cx) = app(cx, true);
    let paired = paired(&mut cx);
    let (first, events) = connect(&mut cx, &paired, "Den");
    let load = Load {
        cast: "a block".into(),
        ..load_of("clip.mp4")
    };
    let (source, again) = (source_of(&load.url), load.clone());
    ask(&mut cx, &first, move |sender| sender.load(&load)).unwrap();
    let (window, block) = playing(&mut cx, &source);

    let (next, _events) = connect(&mut cx, &paired, "Den");
    ask(&mut cx, &next, move |sender| sender.load(&again)).unwrap();
    assert_eq!(playing(&mut cx, &source), (window, block.clone()));
    assert_eq!(blocks(&mut cx, window), 1);
    // It's the next connection's to drive, not the first's.
    assert!(ask(&mut cx, &first, |sender| sender.play()).is_err());
    let (event, _) = next_event(&mut cx, events);
    assert_eq!(event, Event::Replaced);
    ask(&mut cx, &next, |sender| sender.play()).unwrap();
    // The first going doesn't pause it.
    drop(first);
    cx.run_until_parked();
    assert!(block.read_with(&cx, |block, _| block.is_playing()));
}

/// What another Plays casts here, in a new block or in place of what it
/// cast before, is not among the files played lately, nor once played
/// again from its block's playlist: its URL opens nothing once the cast
/// ends. A file that plays there in its place is.
#[gpui::test]
fn what_is_cast_here_is_not_among_the_files_played_lately(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let paired = paired(&mut cx);
    let (sender, _events) = connect(&mut cx, &paired, "Den");
    let noted = |cx: &mut VisualTestContext| cx.update(|_, cx| crate::recents::FILES.list(cx));
    let none: [String; 0] = [];

    let first = load(&mut cx, &sender, "clip.mp4", "One", "a block");
    let (_, block) = playing(&mut cx, &first);
    assert_eq!(noted(&mut cx), none);
    // The one a new block opened with, played again.
    let own = testing::fixture("tone.m4a");
    let there_and_back = |cx: &mut VisualTestContext, cast: &Source| {
        let added = vec![Source::File(own.clone())];
        let adding = block.update(cx, |block, cx| block.add_to_playlist(added, None, cx));
        adding.detach();
        wait_until(cx, |cx| {
            block.read_with(cx, |block, _| block.has_playlist())
        });
        for (direction, plays) in [(1, &Source::File(own.clone())), (-1, cast)] {
            block.update(cx, |block, cx| block.open_neighbor(direction, cx));
            let source = block.read_with(cx, |block, _| block.player().source().clone());
            assert_eq!(&source, plays);
        }
    };
    there_and_back(&mut cx, &first);
    assert_eq!(noted(&mut cx), [own.to_string_lossy()]);

    // And one played in its place, by a connection of its own, as the
    // first's ended with what it cast.
    cx.update(|_, cx| crate::recents::FILES.clear(cx));
    let (sender, _events) = connect(&mut cx, &paired, "Den");
    let next = load(&mut cx, &sender, "clip-subs.mkv", "Two", "a block");
    assert_eq!(playing(&mut cx, &next).1, block, "in its place");
    assert_eq!(noted(&mut cx), none);
    there_and_back(&mut cx, &next);
    assert_eq!(noted(&mut cx), [own.to_string_lossy()]);
}

#[gpui::test]
fn what_is_loaded_before_the_block_of_the_last_load_opens_plays_in_that_block(
    cx: &mut TestAppContext,
) {
    let (_, mut cx) = app(cx, true);
    let paired = paired(&mut cx);
    let made = casts_made(&mut cx);
    let (_sender, _events) = connect(&mut cx, &paired, "Den");
    wait_until(&mut cx, |_| !made.borrow().is_empty());
    let cast = made.borrow()[0].upgrade().unwrap();
    let (first, next) = (load_of("clip.mp4"), load_of("clip-subs.mkv"));
    let source = source_of(&next.url);
    // Both asked at once, before the first block opens.
    cast.update(&mut cx, |cast, cx| {
        cast.load(first, cx).unwrap();
        cast.load(next, cx).unwrap();
    });
    let (window, block) = playing(&mut cx, &source);
    assert_eq!(blocks(&mut cx, window), 1);
    assert_eq!(cast.read_with(&cx, |cast, _| cast.block()), Some(block));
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
    let one = Arc::into_inner(one).expect("one sender");
    meanwhile(&mut cx, move || one.into_inner().unwrap().stop());
    wait_until(&mut cx, |cx| blocks(cx, window) == 2);
    assert!(windows(&mut cx).contains(&window));
    assert!(second.read_with(&cx, |block, _| block.is_playing()));
}

/// A sender's block plays here at its speed, from its load and as it
/// changes, and that speed is said back. A frame step pauses the block
/// and steps it a frame on. A speed past what Plays plays at is refused,
/// and the block plays on as it was.
#[gpui::test]
fn a_senders_speed_plays_here_and_its_frame_steps_step_the_block(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let paired = paired(&mut cx);
    let (sender, _events) = connect(&mut cx, &paired, "Den");
    let load = Load {
        speed: 1.5,
        cast: "a block".into(),
        ..load_of("clip.mp4")
    };
    let source = source_of(&load.url);
    ask(&mut cx, &sender, move |sender| sender.load(&load)).expect("loaded");
    let (_, block) = playing(&mut cx, &source);
    let speed = |cx: &VisualTestContext| block.read_with(cx, |block, _| block.speed());
    assert_eq!(speed(&cx), 1.5);

    ask(&mut cx, &sender, |sender| sender.set_speed(2.0)).unwrap();
    assert_eq!(speed(&cx), 2.0);
    let status = ask(&mut cx, &sender, |sender| sender.status()).unwrap();
    assert_eq!(status.speed, 2.0);

    ask(&mut cx, &sender, |sender| sender.play()).unwrap();
    ask(&mut cx, &sender, |sender| sender.step(true)).unwrap();
    block.read_with(&cx, |block, _| {
        assert!(!block.is_playing());
        let position = block.position();
        assert!(position > 0.0 && position < 0.2, "{position}");
    });

    assert!(ask(&mut cx, &sender, |sender| sender.set_speed(8.0)).is_err());
    assert_eq!(speed(&cx), 2.0);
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

#[gpui::test]
fn a_failure_once_the_cast_is_over_is_not_told(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let paired = paired(&mut cx);
    let (sender, events) = connect(&mut cx, &paired, "Den");
    let clip = load(&mut cx, &sender, "clip.mp4", "Holiday", "a block");
    let (window, block) = playing(&mut cx, &clip);
    // Played another file here, which fails before the receiver hears it
    // opened: it hears of both at once. It's no longer the cast, and the
    // sender is told so, not of the failure.
    let missing = crate::testing::fixture("clip.mp4").with_file_name("none.mp4");
    block.update(&mut cx, |block, cx| {
        block.open_in_place(Source::File(missing), Default::default(), cx);
        crate::testing::until(|| block.player().error().is_some());
    });
    testing::tick(window, &mut cx);
    let (event, mut events) = next_event(&mut cx, events);
    assert_eq!(event, Event::Replaced);
    testing::tick(window, &mut cx);
    // Nothing more is told, till the connection ends.
    turn(&mut cx, false);
    let told = meanwhile(&mut cx, move || network::events::wait(&mut events));
    assert_eq!(told, None);
}

/// The fixture `name` loaded by `sender`, labeled `title`, cast from its
/// block `cast`, with the subtitles of `clip.srt` beside it: the file
/// they're fetched to here, once the block shows them.
fn load_with_subtitles(
    cx: &mut VisualTestContext,
    sender: &Arc<Mutex<Sender>>,
    title: &str,
    cast: &str,
) -> (Entity<Block>, PathBuf) {
    let at = media::testing::http::serve(
        crate::testing::fixture("clip.srt").parent().unwrap().into(),
        None,
    );
    let load = Load {
        title: title.into(),
        cast: cast.into(),
        subtitles: Some(peers::Subtitles::File {
            url: format!("http://{at}/clip.srt"),
            certificate: None,
            stream: 0,
            forced: false,
            class: None,
        }),
        ..load_of("clip.mp4")
    };
    let source = source_of(&load.url);
    ask(cx, sender, move |sender| sender.load(&load)).expect("loaded");
    let (_, block) = playing(cx, &source);
    let fetched = shown_file(cx, &block);
    (block, fetched)
}

/// The subtitle file `block` shows, once it shows one.
fn shown_file(cx: &mut VisualTestContext, block: &Entity<Block>) -> PathBuf {
    let mut fetched = None;
    wait_until(cx, |cx| {
        fetched = block.read_with(cx, |block, _| {
            let info = block.player().info()?;
            let shown = info.subtitle_track?;
            let track = info
                .tracks(TrackKind::Subtitle)
                .find(|t| t.index == shown)?;
            Some(track.file.as_ref()?.path.clone())
        });
        fetched.is_some()
    });
    fetched.unwrap()
}

/// Close `block`, let go of here first, so it goes as it's closed.
fn close(cx: &mut VisualTestContext, block: Entity<Block>) {
    let id = block.entity_id();
    drop(block);
    cx.update(|_, cx| {
        let windows = cx.windows().into_iter().filter_map(PlayerWindowHandle::of);
        for window in windows.collect::<Vec<_>>() {
            window
                .update(cx, |player_window, _, cx| player_window.close(id, cx))
                .ok();
        }
    });
    cx.run_until_parked();
}

#[gpui::test]
fn a_blocks_subtitle_files_go_as_it_closes_and_all_as_receiving_turns_off(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let paired = paired(&mut cx);
    let (one, _events) = connect(&mut cx, &paired, "Den");
    let (two, _events) = connect(&mut cx, &paired, "Den");
    let (first, its) = load_with_subtitles(&mut cx, &one, "One", "a block");
    let (second, theirs) = load_with_subtitles(&mut cx, &two, "Two", "another block");
    assert_ne!(its.parent(), theirs.parent());
    assert!(its.exists() && theirs.exists());

    close(&mut cx, first);
    assert!(!its.parent().unwrap().exists(), "gone with its block");
    assert!(theirs.exists(), "another block's stays");

    turn(&mut cx, false);
    cx.run_until_parked();
    assert!(
        !theirs.parent().unwrap().exists(),
        "gone as receiving turns off"
    );
    // The block stays, showing what it read of them.
    assert!(second.read_with(&cx, |block, _| block.player().info().is_some()));
}

#[gpui::test]
fn a_blocks_subtitle_files_gone_before_it_closes_are_no_error(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let paired = paired(&mut cx);
    let (one, _events) = connect(&mut cx, &paired, "Den");
    let (block, its) = load_with_subtitles(&mut cx, &one, "One", "a block");
    std::fs::remove_dir_all(its.parent().unwrap()).unwrap();
    close(&mut cx, block);
    let left = cx.update(|_, cx| {
        cx.try_global::<Fetched>()
            .map_or(0, |fetched| fetched.0.len())
    });
    assert_eq!(left, 0);
}

#[gpui::test]
fn subtitles_fetched_for_a_block_gone_meanwhile_are_deleted_at_once(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let paired = paired(&mut cx);
    let (sender, _events) = connect(&mut cx, &paired, "Den");
    let clip = load(&mut cx, &sender, "clip.mp4", "Holiday", "a block");
    let (_, block) = playing(&mut cx, &clip);
    let cast = cast_in(&mut cx, &block);
    // Beside the clip under a name of its own, which no other test fetches.
    let name = format!("gone-{:016x}.srt", rand_id());
    let served = std::env::temp_dir().join(format!("plays-served-{:016x}", rand_id()));
    std::fs::create_dir_all(&served).unwrap();
    std::fs::copy(crate::testing::fixture("clip.srt"), served.join(&name)).unwrap();
    let (at, asked) = media::testing::http::serve_noting(served.clone(), None);

    // The block closes, then the fetch it asked for is done, the cast still
    // there.
    close(&mut cx, block);
    let url = format!("http://{at}/{name}");
    cast.update(&mut cx, |cast, cx| {
        cast.fetch((url, None), 0, false, None, cx)
    });
    cx.run_until_parked();
    assert_eq!(*asked.lock().unwrap(), [format!("/{name}")]);
    let kept = std::fs::read_dir(std::env::temp_dir())
        .unwrap()
        .flatten()
        .filter(|folder| folder.path() != served && folder.path().join(&name).exists())
        .count();
    assert_eq!(kept, 0);
    drop(cast);
    std::fs::remove_dir_all(served).unwrap();
}

#[gpui::test]
fn subtitles_fetched_once_others_were_asked_for_are_neither_shown_nor_kept(
    cx: &mut TestAppContext,
) {
    let (_, mut cx) = app(cx, true);
    let paired = paired(&mut cx);
    let (sender, _events) = connect(&mut cx, &paired, "Den");
    let clip = load(&mut cx, &sender, "clip.mp4", "Holiday", "a block");
    let (_, block) = playing(&mut cx, &clip);
    let cast = cast_in(&mut cx, &block);
    let (older, newer) = ("http://h/older.srt", "http://h/newer.srt");
    let ((old, old_file), (new, new_file)) = (fetched_copy(older), fetched_copy(newer));

    // The newer were asked for, and the older are fetched first.
    let kept = cast.update(&mut cx, |cast, cx| {
        let playing = cast.playing.as_mut().unwrap();
        playing.subtitles = Some(Wanted::Fetching { url: newer.into() });
        [
            cast.fetched(older, old_file, cx),
            cast.fetched(newer, new_file, cx),
        ]
    });
    assert_eq!(kept, [false, true]);
    assert_eq!(shown(&mut cx, &block), new);
    assert!(!listed(&mut cx, &block).contains(&old));
    assert_eq!(kept_folders(&mut cx), [new.parent().unwrap()]);
    drop(cast);
    close(&mut cx, block);
    std::fs::remove_dir_all(old.parent().unwrap()).unwrap();
}

#[gpui::test]
fn subtitles_fetched_once_receiving_turned_off_are_not_kept(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let paired = paired(&mut cx);
    let (sender, _events) = connect(&mut cx, &paired, "Den");
    let clip = load(&mut cx, &sender, "clip.mp4", "Holiday", "a block");
    let (_, block) = playing(&mut cx, &clip);
    let cast = cast_in(&mut cx, &block);
    let url = "http://h/late.srt";
    let (path, file) = fetched_copy(url);
    cast.update(&mut cx, |cast, _| {
        let playing = cast.playing.as_mut().unwrap();
        playing.subtitles = Some(Wanted::Fetching { url: url.into() });
    });

    // Receiving turns off; the fetch ends before the connection does.
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.casting.receive = false));
    assert!(!cx.update(|_, cx| Receiving::is_on(cx)));
    let kept = cast.update(&mut cx, |cast, cx| {
        assert!(cast.playing.is_some(), "the cast isn't over yet");
        cast.fetched(url, file, cx)
    });
    assert!(!kept);
    assert_eq!(kept_folders(&mut cx), Vec::<PathBuf>::new());
    assert!(!listed(&mut cx, &block).contains(&path));
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
}

/// Its folder is made new, for this user alone, and never one, or a link,
/// that another put there first.
#[test]
fn a_subtitle_files_folder_is_new_and_its_users_alone() {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};

    let path = kept_as("http://a/x.srt");
    let folder = path.parent().unwrap();
    made(&path).unwrap();
    let found = std::fs::symlink_metadata(folder).unwrap();
    assert!(found.is_dir());
    assert_eq!(found.mode() & 0o777, 0o700);

    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o777)).unwrap();
    let refused = |path: &Path| made(path).unwrap_err().kind();
    let there = std::io::ErrorKind::AlreadyExists;
    assert_eq!(refused(&path), there, "made before");
    let link = kept_as("http://a/x.srt");
    symlink(folder, link.parent().unwrap()).unwrap();
    assert_eq!(refused(&link), there, "a link");
    assert_eq!(std::fs::read_dir(folder).unwrap().count(), 0);
    std::fs::remove_file(link.parent().unwrap()).unwrap();
    std::fs::remove_dir(folder).unwrap();
}

#[test]
fn folders_already_gone_are_no_error_and_those_that_cant_go_are_said() {
    let root = std::env::temp_dir().join(format!("plays-delete-{:016x}", rand_id()));
    let folder = root.join("a");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("x.srt"), "1").unwrap();
    // Not a folder: it can't go as one.
    let file = root.join("b.srt");
    std::fs::write(&file, "1").unwrap();
    let gone = root.join("gone");
    assert_eq!(
        delete([folder.clone(), gone, file.clone()]),
        std::slice::from_ref(&file)
    );
    assert!(!folder.exists());
    assert!(file.exists());
    std::fs::remove_dir_all(root).unwrap();
}

/// A sender cutting the bars has them cut here, per shot, as its own
/// frames say; a shape Plays has no crop for is none.
#[test]
fn a_crop_of_0_cuts_the_bars_and_an_unknown_one_none() {
    let cropped = |crop| {
        let changes = peers::Changes {
            crop,
            ..peers::Changes::default()
        };
        played_as(&changes, Tone::Auto, Filters::default())
            .picture
            .crop
    };
    assert_eq!(cropped(Some(0.0)), Some(media::framing::BARS_CUT));
    assert_eq!(cropped(Some(1.0)), Some(CROPS[1]));
    assert_eq!(cropped(Some(1.25)), None);
    assert_eq!(cropped(None), None);
}

/// The fixture `name`, served by a server of its own as a cast to this
/// Plays is, over TLS, with `beside` it: a load of it as its sender says
/// it, told the certificate.
fn sent_over_tls(
    name: &str,
    beside: impl FnOnce(&mut stream_server::Server, &stream_server::Cast, &mut Load),
) -> (stream_server::Server, Load) {
    let here = std::net::SocketAddr::from(([127, 0, 0, 1], 0));
    let mut server = stream_server::testing::server(here);
    let file = stream_server::Source::File(testing::fixture(name));
    let request = stream_server::CastRequest::new(file, stream_server::Profile::player());
    let cast = server.add(request, here).unwrap();
    let url = cast.url();
    assert!(url.starts_with("https://"), "{url}");
    let mut load = Load {
        certificate: cast.certificate_of(&url).map(str::to_owned),
        title: "Holiday".into(),
        cast: "a block".into(),
        autoplay: false,
        ..Load::new(url)
    };
    beside(&mut server, &cast, &mut load);
    (server, load)
}

/// Whether what's at `url` is fetched with the certificate that `block` has
/// for it.
fn fetches(cx: &mut VisualTestContext, block: &Entity<Block>, url: &str) -> bool {
    let certificates = block.read_with(cx, |block, _| block.player().certificates().clone());
    decoder::fetch_small(url, certificates.of(url), MAX_SUBTITLES).is_ok()
}

/// What another Plays sends over TLS plays here with its subtitles, told
/// the certificate, which its block keeps though its sender goes.
#[gpui::test]
fn what_is_sent_over_tls_plays_with_its_subtitles(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let paired = paired(&mut cx);
    let made = casts_made(&mut cx);
    let (sender, _events) = connect(&mut cx, &paired, "Den");
    let (_server, load) = sent_over_tls("clip.mp4", |server, cast, load| {
        let url = server
            .add_beside(cast, &testing::fixture("clip.srt"))
            .unwrap();
        load.subtitles = Some(Subtitles::File {
            certificate: cast.certificate_of(&url).map(str::to_owned),
            url,
            stream: 0,
            forced: false,
            class: None,
        });
    });
    let url = load.url.clone();
    let source = source_of(&url);
    ask(&mut cx, &sender, move |sender| sender.load(&load)).expect("loaded");
    let (_, block) = playing(&mut cx, &source);
    let shown = shown_file(&mut cx, &block);
    assert!(shown.ends_with("beside1.srt"), "{}", shown.display());
    assert!(fetches(&mut cx, &block, &url), "taken while it plays");
    drop(sender);
    wait_until(&mut cx, |cx| {
        let made = made.borrow();
        let cast = made.last().unwrap().upgrade();
        cast.is_none_or(|cast| cast.read_with(cx, |cast, _| cast.playing.is_none()))
    });
    assert!(fetches(&mut cx, &block, &url), "though its sender went");
}

/// A cover sent over TLS shows, told its certificate.
#[gpui::test]
fn a_cover_sent_over_tls_shows(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let paired = paired(&mut cx);
    let (sender, _events) = connect(&mut cx, &paired, "Den");
    let (_server, load) = sent_over_tls("tone.m4a", |server, cast, load| {
        let mut picture = std::io::Cursor::new(Vec::new());
        image::RgbImage::new(48, 48)
            .write_to(&mut picture, image::ImageFormat::Png)
            .unwrap();
        let url = server.add_picture(cast, picture.get_ref()).unwrap();
        load.cover = Some(peers::Cover {
            certificate: cast.certificate_of(&url).map(str::to_owned),
            url,
        });
    });
    let source = source_of(&load.url);
    ask(&mut cx, &sender, move |sender| sender.load(&load)).expect("loaded");
    let (_, block) = playing(&mut cx, &source);
    wait_until(&mut cx, |cx| {
        block.read_with(cx, |block, _| block.player().cover_known())
    });
    let cover = block.read_with(&cx, |block, _| {
        block.cover().map(|cover| cover.size(0).width.0)
    });
    assert_eq!(cover, Some(48));
}

/// A server that proves itself with another certificate than the one its
/// sender told, or with one its sender told nothing of, is played nothing
/// from.
#[gpui::test]
fn a_server_not_proven_is_played_nothing_from(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let paired = paired(&mut cx);
    let (_other, others) = sent_over_tls("clip.mp4", |_, _, _| {});
    let (_server, own) = sent_over_tls("clip.mp4", |_, _, _| {});
    for certificate in [others.certificate, None] {
        let (sender, events) = connect(&mut cx, &paired, "Den");
        let load = Load {
            certificate,
            ..own.clone()
        };
        ask(&mut cx, &sender, move |sender| sender.load(&load)).expect("asked");
        crate::receiving::tests::told_it_failed(&mut cx, &sender, events);
    }
}

/// Another file cast to the block has only its own server's certificate
/// taken.
#[gpui::test]
fn what_is_cast_next_to_the_block_has_only_its_own_server_proven(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let paired = paired(&mut cx);
    let (sender, _events) = connect(&mut cx, &paired, "Den");
    let served = [(); 2].map(|()| sent_over_tls("clip.mp4", |_, _, _| {}));
    let [first, next] = served.each_ref().map(|(_, load)| load.clone());
    let urls = [first.url.clone(), next.url.clone()];
    let mut blocks = Vec::new();
    for load in [first, next] {
        let source = source_of(&load.url);
        ask(&mut cx, &sender, move |sender| sender.load(&load)).expect("loaded");
        blocks.push(playing(&mut cx, &source).1);
    }
    let [first, next] = blocks.as_slice() else {
        unreachable!("a block for each load");
    };
    assert_eq!(first, next, "in the same block");
    let next = next.clone();
    assert_eq!(urls.map(|url| fetches(&mut cx, &next, &url)), [false, true]);
}
