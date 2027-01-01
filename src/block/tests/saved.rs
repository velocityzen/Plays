use gpui::{AppContext as _, Entity, TestAppContext, VisualTestContext};

use super::super::tests::opened;
use super::*;
use crate::progress::{self, Kept, Note};
use crate::settings::{Save, Settings};
use crate::testing::{self, fixture, wait_until};

/// The block of `saved`, saved to a file and read again.
fn brought_back(saved: &SavedBlock, cx: &mut TestAppContext) -> (VisualTestContext, Entity<Block>) {
    let text = serde_json::to_string(saved).unwrap();
    let read: SavedBlock = serde_json::from_str(&text).unwrap();
    assert_eq!(read, *saved, "{text}");
    let (_, mut cx) = testing::start(cx);
    let block = cx.new(|cx| Block::bring_back(&read, None, cx));
    (cx, block)
}

/// Tick it as its window does, till it plays.
fn starts(block: &Entity<Block>, cx: &mut VisualTestContext) {
    wait_until(cx, |cx| {
        block.update(cx, |block, cx| {
            block.tick(cx);
            block.has_started()
        })
    });
}

fn known(block: &Entity<Block>, cx: &mut VisualTestContext) {
    wait_until(cx, |cx| {
        block.update(cx, |block, cx| {
            // It's in no window that ticks it.
            block.hear(cx);
            block.player().is_known()
        })
    });
}

fn file(name: &str) -> String {
    source::address(&fixture(name))
}

fn saved(source: String) -> SavedBlock {
    SavedBlock {
        label: None,
        volume: 1.0,
        muted: false,
        source,
        playlist: Vec::new(),
        place: None,
        suspect: false,
    }
}

#[gpui::test]
fn a_block_comes_back_paused_as_it_was(cx: &mut TestAppContext) {
    let was = SavedBlock {
        volume: 0.3,
        muted: true,
        // A stream too, and the same file twice.
        playlist: vec![
            file("clip.mp4"),
            "https://user:secret@example.com/live.m3u8?key=1".to_owned(),
            file("clip.mp4"),
        ],
        place: Some(2),
        ..saved(file("clip.mp4"))
    };
    let (mut cx, block) = brought_back(&was, cx);
    known(&block, &mut cx);
    block.read_with(&cx, |block, _| {
        assert!(!block.is_playing(), "paused");
        assert!(!block.is_held());
        assert_eq!(block.saved(Saving::Quitting), Some(was.clone()));
    });
}

/// The next launch can start from another folder.
#[gpui::test]
fn a_file_opened_by_a_relative_path_is_saved_by_its_whole_path(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let source = Source::File("films/a.mp4".into());
    let list = vec![source.clone(), Source::File("films/b.mp4".into())];
    let block = cx.new(|cx| Block::new(source, list, false, None, cx));
    let was = block.read_with(&cx, |block, _| block.saved(Saving::Quitting));
    let whole = |name: &str| {
        let folder = std::env::current_dir().unwrap();
        source::address(&folder.join("films").join(name))
    };
    let was = was.unwrap();
    assert_eq!(was.source, whole("a.mp4"));
    assert_eq!(was.playlist, [whole("a.mp4"), whole("b.mp4")]);
}

#[gpui::test]
fn a_file_outside_the_playlist_comes_back_outside_it(cx: &mut TestAppContext) {
    let was = SavedBlock {
        playlist: vec![file("clip.mp4"), file("tone.m4a")],
        ..saved(file("clip.mp4"))
    };
    let (cx, block) = brought_back(&was, cx);
    let again = block.read_with(&cx, |block, _| block.saved(Saving::Quitting));
    assert_eq!(again, Some(was));
}

/// The place saved is of another file, or past the end, as somebody changed
/// the file.
#[gpui::test]
fn a_place_that_is_not_the_files_is_left_out(cx: &mut TestAppContext) {
    for place in [1, 2, usize::MAX] {
        let was = SavedBlock {
            playlist: vec![file("clip.mp4"), file("tone.m4a")],
            place: Some(place),
            ..saved(file("clip.mp4"))
        };
        let (cx, block) = brought_back(&was, cx);
        let again = block.read_with(&cx, |block, _| block.saved(Saving::Quitting));
        assert_eq!(again, Some(SavedBlock { place: None, ..was }));
    }
}

#[gpui::test]
fn a_file_is_a_suspect_until_it_was_open_for_a_while(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx)
        })
        .unwrap();
    let block = opened(window, &mut cx);
    let suspect = |saving, cx: &VisualTestContext| {
        let saved = block.read_with(cx, |block, _| block.saved(saving));
        saved.unwrap().suspect
    };
    let note = |cx: &mut VisualTestContext| block.update(cx, |block, _| block.note_saved());

    note(&mut cx);
    assert!(suspect(Saving::Running, &cx), "just known");
    assert!(!suspect(Saving::Quitting, &cx), "it did not end Plays");
    note(&mut cx);
    assert!(!suspect(Saving::Running, &cx), "open still");

    // The next file is trusted on its own.
    block.update(&mut cx, |block, cx| {
        block.reopen_as(Source::File(fixture("tone.m4a")), Opening::Paused, None, cx)
    });
    assert!(suspect(Saving::Running, &cx), "another file");
    note(&mut cx);
    note(&mut cx);
    note(&mut cx);
    known(&block, &mut cx);
    note(&mut cx);
    note(&mut cx);
    assert!(!suspect(Saving::Running, &cx));
}

/// A file that isn't there does not end Plays: it says so, each launch.
#[gpui::test]
fn a_file_that_is_gone_keeps_its_block_and_says_so(cx: &mut TestAppContext) {
    let was = saved(source::address(std::path::Path::new("/nowhere/gone.mp4")));
    let (mut cx, block) = brought_back(&was, cx);
    wait_until(&mut cx, |cx| {
        block.read_with(cx, |block, _| block.player().error().is_some())
    });
    block.update(&mut cx, |block, _| {
        block.note_saved();
        block.note_saved();
        assert_eq!(block.title.to_string(), "gone.mp4", "which file");
        assert!(!block.is_held());
        assert_eq!(block.saved(Saving::Running), Some(was.clone()));
    });
}

#[gpui::test]
fn a_file_that_can_be_what_ended_plays_opens_only_once_played(cx: &mut TestAppContext) {
    let was = SavedBlock {
        suspect: true,
        ..saved(file("clip.mp4"))
    };
    let (mut cx, block) = brought_back(&was, cx);
    block.update(&mut cx, |block, cx| {
        block.tick(cx);
        assert!(block.is_held());
        assert_eq!(block.player().error().as_deref(), Some(HELD));
        assert!(!block.changes(), "nothing to wait for");
        // It stays a suspect, however Plays ends.
        block.note_saved();
        block.note_saved();
        assert_eq!(block.saved(Saving::Running), Some(was.clone()));
        assert_eq!(block.saved(Saving::Quitting), Some(was.clone()));
    });

    block.update(&mut cx, |block, _| block.play());
    assert!(
        block.read_with(&cx, |block, _| block.changes()),
        "to open it"
    );
    starts(&block, &mut cx);
    block.read_with(&cx, |block, _| {
        assert!(!block.is_held());
        assert!(block.is_playing());
        assert_eq!(block.player().error(), None);
    });
}

/// It has the volume that was set while it wasn't open.
#[gpui::test]
fn a_file_not_opened_keeps_its_volume_as_it_opens(cx: &mut TestAppContext) {
    let was = SavedBlock {
        volume: 0.4,
        muted: true,
        suspect: true,
        playlist: vec![file("tone.m4a"), file("clip.mp4")],
        place: Some(1),
        ..saved(file("clip.mp4"))
    };
    let (mut cx, block) = brought_back(&was, cx);
    block.update(&mut cx, |block, _| block.play());
    starts(&block, &mut cx);
    let again = block.read_with(&cx, |block, _| block.saved(Saving::Quitting));
    let want = SavedBlock {
        suspect: false,
        ..was
    };
    assert_eq!(again, Some(want), "not the next of its playlist");
}

/// A block comes back as loud as it was, but no louder than the maximum
/// volume.
#[gpui::test]
fn a_block_comes_back_no_louder_than_the_maximum(cx: &mut TestAppContext) {
    for (volume, max, comes_back) in [(1.5, 2.0, 1.5), (1.5, 1.0, 1.0), (7.0, 2.0, 2.0)] {
        let was = SavedBlock {
            volume,
            ..saved(file("clip.mp4"))
        };
        let (_, mut cx) = testing::start(cx);
        cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.max_volume = max));
        let block = cx.new(|cx| Block::bring_back(&was, None, cx));
        known(&block, &mut cx);
        let again = block.read_with(&cx, |block, _| block.saved(Saving::Quitting));
        assert_eq!(again.unwrap().volume, comes_back);
    }
}

/// Its place in the file stays saved while it isn't open, and it goes on from
/// there as it's played.
#[gpui::test]
fn a_file_not_opened_goes_on_from_where_it_was(cx: &mut TestAppContext) {
    let path = fixture("clip.mp4");
    let was = SavedBlock {
        suspect: true,
        ..saved(file("clip.mp4"))
    };
    let (_, mut cx) = testing::start(cx);
    let block = cx.update(|_, cx| {
        let left = Note {
            file: path.clone(),
            position: 1.0,
            duration: 2.0,
            kept: Kept::default(),
        };
        progress::note([left], false, cx);
        cx.new(|cx| {
            let mut block = Block::bring_back(&was, None, cx);
            block.resume(cx);
            block
        })
    });
    let left = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            progress::note(block.read(cx).progress(cx), false, cx);
            progress::recall(&path, false, cx)
        })
    };
    assert_eq!(left(&mut cx), Some(1.0));
    block.update(&mut cx, |block, _| block.play());
    starts(&block, &mut cx);
    let position = block.read_with(&cx, |block, _| block.position());
    assert!(position >= 1.0, "from {position}");
}

#[test]
fn what_an_older_file_does_not_have_is_as_in_a_new_block() {
    let read: SavedBlock =
        serde_json::from_str(r#"{"source": "/videos/a.mp4", "volume": 0.5}"#).unwrap();
    let want = SavedBlock {
        volume: 0.5,
        ..saved("/videos/a.mp4".to_owned())
    };
    assert_eq!(read, want);
}
