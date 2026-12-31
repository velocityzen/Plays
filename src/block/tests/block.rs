use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::json;

use super::*;
use crate::api::{self, Invocation, Target};
use crate::player_window::PlayerWindowHandle;
use crate::settings::Save;
use crate::testing::{self, fixture};
use media::framing::{ASPECT_RATIOS, CROPS};
use media::testing::made::media;
use media::tracks::TrackKind;

/// The block `window` has, once it has one and its file has opened.
pub(super) fn opened(window: PlayerWindowHandle, cx: &mut VisualTestContext) -> Entity<Block> {
    let block = |cx: &TestAppContext| {
        window
            .read_with(cx, |player_window, _| {
                player_window.all_blocks().first().cloned()
            })
            .unwrap()
    };
    testing::wait_until(cx, |cx| {
        block(cx).is_some_and(|view| {
            view.read_with(cx, |view, _| {
                view.player().is_known() && view.player().subtitles_settled()
            })
        })
    });
    block(cx).unwrap()
}

#[gpui::test]
fn a_live_stream_is_recorded_to_seek_back_in_as_settings_say(cx: &mut TestAppContext) {
    use media::testing::{http, stream_media};

    let (window, mut cx) = testing::start(cx);
    let addr = http::serve_live(stream_media().join("stream.ts"), 4.0);
    let live = || Source::parse_url(&format!("http://{addr}/live.ts")).unwrap();
    let recording = |megabytes, cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            Settings::update(cx, Save::Later, |s| s.live_recording_megabytes = megabytes)
        });
    };
    let seeks_back = |block: &Entity<Block>, cx: &mut VisualTestContext| {
        testing::wait_until(cx, |cx| {
            block.read_with(cx, |view, _| view.player().is_known())
        });
        block.read_with(cx, |view, _| {
            assert!(view.player().is_live());
            view.player().seeks_back()
        })
    };
    let players = |cx: &TestAppContext| {
        window
            .read_with(cx, |player_window, _| player_window.all_blocks())
            .unwrap()
    };
    let open = |cx: &mut VisualTestContext| {
        let before = players(cx).len();
        window
            .update(cx, |player_window, _, cx| {
                player_window.open_sources(vec![live()], cx)
            })
            .unwrap();
        testing::wait_until(cx, |cx| players(cx).len() > before);
        players(cx).pop().unwrap()
    };

    let block = open(&mut cx);
    assert!(seeks_back(&block, &mut cx), "recorded, 2 GB by default");
    recording(0, &mut cx);
    let unrecorded = open(&mut cx);
    assert!(!seeks_back(&unrecorded, &mut cx), "none recorded");

    // Another stream in a block's place, as it's set now.
    block.update(&mut cx, |view, cx| view.switch_to(live(), true, cx));
    assert!(!seeks_back(&block, &mut cx));
    recording(512, &mut cx);
    unrecorded.update(&mut cx, |view, cx| view.switch_to(live(), true, cx));
    assert!(seeks_back(&unrecorded, &mut cx));
}

/// How `block` shows its picture, and its audio and subtitle delays.
fn set(block: &Entity<Block>, cx: &VisualTestContext) -> (Adjustments, f64, f64) {
    block.read_with(cx, |view, _| {
        let player = view.player();
        (
            view.adjustments(),
            player.audio_delay(),
            player.subtitle_delay(),
        )
    })
}

#[gpui::test]
fn a_file_opened_again_shows_and_syncs_as_it_was_set_to(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let open = |cx: &mut VisualTestContext| {
        window
            .update(cx, |player_window, _, cx| {
                player_window.open_paths(vec![fixture("clip-subs.mkv")], cx)
            })
            .unwrap();
        opened(window, cx)
    };
    let block = open(&mut cx);
    block.update(&mut cx, |view, cx| {
        view.rotate(1, cx);
        view.flip_horizontally(cx);
        view.set_aspect_ratio(Some(ASPECT_RATIOS[0]), cx);
        view.set_crop(Some(CROPS[3]), cx);
        view.set_audio_delay(Seconds(0.25), cx);
        view.set_subtitle_delay(Seconds(-0.5), cx);
    });
    let adjusted = set(&block, &cx);
    assert_ne!(adjusted.0, Adjustments::default());
    assert_eq!((adjusted.1, adjusted.2), (0.25, -0.5));

    // Another file in its place shows as it is, though synced as this one
    // was; this one again, as it was.
    block.update(&mut cx, |view, cx| {
        view.play_instead(fixture("clip.mp4"), cx)
    });
    assert_eq!(set(&block, &cx), (Adjustments::default(), 0.25, -0.5));
    opened(window, &mut cx);
    block.update(&mut cx, |view, cx| {
        view.play_instead(fixture("clip-subs.mkv"), cx)
    });
    assert_eq!(set(&block, &cx), adjusted, "in the same block");

    // In a block of its own.
    opened(window, &mut cx);
    TestAppContext::update(&cx, |cx| api::run(Invocation::new("block.close"), cx)).unwrap();
    cx.run_until_parked();
    let block = open(&mut cx);
    assert_eq!(set(&block, &cx), adjusted, "in a block of its own");
}

/// Two episodes in a folder of their own, each clip-languages.mkv: English
/// (1) and German (2) audio, and English (3) and French (4) subtitles.
fn episodes_in_languages() -> [PathBuf; 2] {
    let clip = fixture("clip-languages.mkv");
    let clip = clip.to_str().expect("a path in UTF-8");
    ["1", "2"].map(|episode| {
        media(
            &format!("languages/{episode}.mkv"),
            &["-i", clip, "-map", "0", "-c", "copy"],
        )
    })
}

/// What `block` plays once its file has opened and its folder is looked
/// through: its audio and subtitle tracks, and their delays.
fn plays(
    block: &Entity<Block>,
    cx: &mut VisualTestContext,
) -> (Option<usize>, Option<usize>, f64, f64) {
    testing::wait_until(cx, |cx| {
        block.read_with(cx, |view, _| {
            let player = view.player();
            player.is_known() && player.subtitles_settled() && view.knows_neighbors()
        })
    });
    block.read_with(cx, |view, _| {
        let player = view.player();
        let info = player.info().expect("known");
        (
            info.audio_track,
            info.subtitle_track,
            player.audio_delay(),
            player.subtitle_delay(),
        )
    })
}

#[gpui::test]
fn the_next_or_previous_file_plays_as_the_one_before_was_picked_to(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.languages.audio = vec!["eng".to_owned()];
            s.languages.subtitles = vec!["eng".to_owned()];
        });
    });
    let [first, _] = episodes_in_languages();
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![first], cx)
        })
        .unwrap();
    let block = opened(window, &mut cx);
    assert_eq!(
        plays(&block, &mut cx),
        (Some(1), Some(3), 0.0, 0.0),
        "as preferred"
    );
    let step = |direction: i32, cx: &mut VisualTestContext| {
        block.update(cx, |view, cx| view.open_neighbor(direction, cx));
        cx.run_until_parked();
        plays(&block, cx)
    };

    block.update(&mut cx, |view, cx| {
        view.select_track_number(TrackKind::Audio, Some(2), cx);
        view.select_track_number(TrackKind::Subtitle, Some(2), cx);
        view.set_audio_delay(Seconds(0.25), cx);
        view.set_subtitle_delay(Seconds(-0.5), cx);
    });
    assert_eq!(
        step(1, &mut cx),
        (Some(2), Some(4), 0.25, -0.5),
        "the next as the first was picked to play"
    );

    // Hidden in the second; the first is as picked in it, and the second
    // as in it, hidden, though French was picked in the first.
    block.update(&mut cx, |view, cx| view.turn_subtitles(|_| false, cx));
    assert_eq!(step(-1, &mut cx), (Some(2), Some(4), 0.25, -0.5));
    assert_eq!(step(1, &mut cx), (Some(2), None, 0.25, -0.5));

    // With nothing kept of files, what's picked goes on past a file nothing
    // is picked in.
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.resume_files = false));
    block.update(&mut cx, |view, cx| {
        view.select_track_number(TrackKind::Subtitle, Some(1), cx);
    });
    assert_eq!(step(-1, &mut cx), (Some(2), Some(3), 0.25, -0.5));
    assert_eq!(step(1, &mut cx), (Some(2), Some(3), 0.25, -0.5));
}

#[gpui::test]
fn the_file_opened_next_previews_frames_over_the_seek_bar_as_settings_say(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let [first, _] = episodes_in_languages();
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![first], cx)
        })
        .unwrap();
    let block = opened(window, &mut cx);
    let previews = |direction: i32, cx: &mut VisualTestContext| {
        block.update(cx, |view, cx| view.open_neighbor(direction, cx));
        cx.run_until_parked();
        plays(&block, cx);
        block.read_with(cx, |view, _| view.player().has_previews())
    };
    let set = |on: bool, cx: &mut VisualTestContext| {
        cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.seek_preview = on));
    };
    // Its neighbors found, to open them.
    plays(&block, &mut cx);
    assert!(block.read_with(&cx, |view, _| view.player().has_previews()));
    set(false, &mut cx);
    assert!(!previews(1, &mut cx), "the next opens with none");
    set(true, &mut cx);
    assert!(previews(-1, &mut cx), "the one before opens with them");
}

/// Play `block` from just before its end, ticking it as its window does,
/// the app's clock a `STEP` on each time once it has what's due, until
/// `done`: whether it was, within 10 seconds of it. A file it has just
/// gone on to may not have said how long it is yet.
fn play_out_until(
    block: &Entity<Block>,
    cx: &mut VisualTestContext,
    mut done: impl FnMut(&Block) -> bool,
) -> bool {
    testing::wait_until(cx, |cx| {
        block.read_with(cx, |view, _| view.duration().is_some())
    });
    block.update(cx, |view, cx| {
        let duration = view.duration().expect("its length");
        view.seek_to(Seconds(duration - 0.2), cx);
        view.play();
    });
    (0..100).any(|_| {
        testing::step_clock(cx, testing::STEP);
        block.update(cx, |view, cx| view.background_tick(cx));
        block.read_with(cx, |view, _| done(view))
    })
}

/// The name of the file `block` plays, and whether it plays it.
fn playing_file(block: &Entity<Block>, cx: &VisualTestContext) -> (String, bool) {
    block.read_with(cx, |view, _| {
        let name = view.file().and_then(Path::file_name).expect("a file");
        (name.to_string_lossy().into_owned(), view.is_playing())
    })
}

#[gpui::test]
fn the_next_episode_plays_once_one_ends_as_settings_say(cx: &mut TestAppContext) {
    let (first, _) = testing::episodes();
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![first], cx)
        })
        .unwrap();
    let block = opened(window, &mut cx);
    testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |view, _| view.knows_neighbors())
    });
    for _ in 0..10 {
        block.update(&mut cx, |view, cx| view.background_tick(cx));
        cx.run_until_parked();
    }
    assert_eq!(
        playing_file(&block, &cx),
        ("1.mkv".to_owned(), true),
        "playing, not yet at its end"
    );

    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.play_next_episode = false));
    let ended = play_out_until(&block, &mut cx, |view| view.player().has_played_out());
    assert!(ended, "it ends");
    for _ in 0..10 {
        block.update(&mut cx, |view, cx| view.background_tick(cx));
        cx.run_until_parked();
    }
    assert_eq!(
        playing_file(&block, &cx),
        ("1.mkv".to_owned(), false),
        "turned off"
    );

    // On, as by default, it plays, whatever Settings say of files that
    // open.
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.play_next_episode = Settings::default().play_next_episode;
            s.autoplay = false;
        });
    });
    let next = play_out_until(&block, &mut cx, |view| {
        view.is_playing() && view.file().and_then(Path::file_name) == Some("2.mkv".as_ref())
    });
    assert!(
        next,
        "the next episode plays: {:?}",
        playing_file(&block, &cx)
    );

    // The last one played to its end stays there.
    testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |view, _| view.knows_neighbors())
    });
    let ended = play_out_until(&block, &mut cx, |view| view.player().has_played_out());
    assert!(ended, "the last ends");
    for _ in 0..10 {
        block.update(&mut cx, |view, cx| view.background_tick(cx));
        cx.run_until_parked();
    }
    assert_eq!(
        playing_file(&block, &cx),
        ("2.mkv".to_owned(), false),
        "the last"
    );
}

#[gpui::test]
fn subtitles_are_told_how_the_video_is_encoded(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx)
        })
        .unwrap();
    let block = opened(window, &mut cx);
    let (framing, video) = block.read_with(&cx, |view, _| {
        let info = view.playback.local().info();
        let video = info.and_then(|info| info.video_details.as_ref().and_then(|video| video.ycbcr));
        (view.framing(), video)
    });
    assert!(video.is_some());
    assert_eq!(
        framing.and_then(|framing| subtitles::render::Framing::ycbcr(&framing)),
        video
    );
}

#[gpui::test]
fn forced_subtitles_alone_turn_on_and_off_in_bitmap_subtitles(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![media::testing::forced_media()], cx)
        })
        .unwrap();
    let block = opened(window, &mut cx);
    // Nothing else shows, so the audio's pictures, forced.
    testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |view, _| view.shows_forced_alone())
    });
    let run = |command: &str, cx: &mut VisualTestContext| {
        TestAppContext::update(cx, |cx| api::run(Invocation::new(command), cx)).unwrap();
        let noted = block.read_with(cx, |view, _| view.noted());
        let state = TestAppContext::update(cx, |cx| {
            api::state("block.subtitles.forced.toggle", &Target::default(), cx)
        });
        let inspected =
            TestAppContext::update(cx, |cx| api::run(Invocation::new("block.inspect"), cx));
        (
            state.unwrap(),
            inspected.unwrap()["forced_subtitles"].clone(),
            noted,
        )
    };
    let all = (json!(false), json!(false), Some("All Subtitles".to_owned()));
    let forced = (
        json!(true),
        json!(true),
        Some("Forced Subtitles Only".to_owned()),
    );

    assert_eq!(run("block.subtitles.forced.toggle", &mut cx), all);
    // As they are, they're left so, the note showing too.
    let before = |cx: &mut VisualTestContext| block.update(cx, |view, cx| view.note("Before", cx));
    before(&mut cx);
    assert_eq!(
        run("block.subtitles.forced.off", &mut cx),
        (json!(false), json!(false), Some("Before".to_owned()))
    );
    assert_eq!(run("block.subtitles.forced.toggle", &mut cx), forced);
    before(&mut cx);
    assert_eq!(
        run("block.subtitles.forced.on", &mut cx),
        (json!(true), json!(true), Some("Before".to_owned()))
    );
    assert_eq!(run("block.subtitles.forced.off", &mut cx), all);

    // Kept for the file, to show so again.
    block.update(&mut cx, |view, cx| {
        view.play_instead(fixture("clip.mp4"), cx)
    });
    opened(window, &mut cx);
    block.update(&mut cx, |view, cx| {
        view.play_instead(media::testing::forced_media(), cx)
    });
    testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |view, _| view.shows_subtitles())
    });
    assert!(
        block.read_with(&cx, |view, _| !view.shows_forced_alone()),
        "all of them"
    );
    assert_eq!(run("block.subtitles.forced.on", &mut cx), forced);

    block.update(&mut cx, |view, cx| view.turn_subtitles(|_| false, cx));
    assert_eq!(
        run("block.subtitles.forced.on", &mut cx),
        (
            json!(false),
            json!(false),
            Some("No bitmap subtitles".to_owned())
        ),
        "none show"
    );
}

#[gpui::test]
fn text_subtitles_show_whole(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.languages.subtitles = vec!["eng".to_owned()]
        });
    });
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip-languages.mkv")], cx)
        })
        .unwrap();
    let block = opened(window, &mut cx);
    block.update(&mut cx, |view, cx| view.turn_forced(|_| true, cx));
    let turned = block.read_with(&cx, |view, _| {
        (
            view.shows_subtitles(),
            view.shows_forced_alone(),
            view.noted(),
        )
    });
    assert_eq!(
        turned,
        (true, false, Some("No bitmap subtitles".to_owned()))
    );
}

/// A file in a playlist that can't play while it's set to gives way to
/// the next, which plays, saying so. It does with Loop on too, as it has no
/// end to start again from.
#[gpui::test]
fn a_file_in_a_playlist_that_cant_play_gives_way_to_the_next(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.several_files = crate::settings::SeveralFiles::Playlist;
        });
    });
    let broken = crate::files::test_folder("playlist-cant-play").join("broken.mp4");
    std::fs::create_dir_all(broken.parent().unwrap()).unwrap();
    std::fs::write(&broken, b"not a video, nor anything else").unwrap();
    for loops in [false, true] {
        let paths = vec![broken.clone(), fixture("tone.m4a")];
        window
            .update(&mut cx, |player_window, _, cx| {
                player_window.open_paths(paths, cx)
            })
            .unwrap();
        let block = opened_or_failed(window, &mut cx);
        block.update(&mut cx, |view, _| view.set_looping(loops));
        testing::wait_until(&mut cx, |cx| {
            block.update(cx, |view, cx| view.background_tick(cx));
            block.read_with(cx, |view, _| {
                view.is_playing()
                    && view.file().and_then(Path::file_name) == Some("tone.m4a".as_ref())
            })
        });
        assert_eq!(
            block.read_with(&cx, |view, _| view.noted()).as_deref(),
            Some("Can't play broken.mp4"),
            "loops: {loops}"
        );
        close_front(&mut cx);
    }
}

/// Open `files` in `window`, as Settings say: the block they open in,
/// once its file has opened, the first block there.
fn open_in(
    window: PlayerWindowHandle,
    files: &[&str],
    cx: &mut VisualTestContext,
) -> Entity<Block> {
    let paths = files.iter().map(|file| fixture(file)).collect();
    open_paths_in(window, paths, cx)
}

/// Open the files at `paths` in `window`, as [`open_in`] does.
fn open_paths_in(
    window: PlayerWindowHandle,
    paths: Vec<PathBuf>,
    cx: &mut VisualTestContext,
) -> Entity<Block> {
    window
        .update(cx, |player_window, _, cx| {
            player_window.open_paths(paths, cx)
        })
        .unwrap();
    opened(window, cx)
}

/// Close the block in front, leaving its file where it is.
fn close_front(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    TestAppContext::update(cx, |cx| api::run(Invocation::new("block.close"), cx)).unwrap();
    cx.run_until_parked();
}

/// Where `block` is, the audio track it plays, how late it's heard, and
/// where it is in its playlist.
fn as_opened(
    block: &Entity<Block>,
    cx: &mut VisualTestContext,
) -> (f64, Option<usize>, f64, Option<String>) {
    cx.run_until_parked();
    block.read_with(cx, |view, _| {
        (
            view.position(),
            view.picked(TrackKind::Audio),
            view.player().audio_delay(),
            view.playlist_counter(),
        )
    })
}

/// Play the next file in `block`'s playlist, `file`, once it has opened.
fn next_in_playlist(block: &Entity<Block>, file: &str, cx: &mut VisualTestContext) {
    block.update(cx, |view, cx| view.open_neighbor(1, cx));
    testing::wait_until(cx, |cx| {
        block.read_with(cx, |view, _| {
            view.player().is_known() && view.file().and_then(Path::file_name) == Some(file.as_ref())
        })
    });
}

/// Leave clip-languages.mkv a second in, its second audio track playing,
/// heard 0.2 s late; and clip.mp4 a second in.
fn leave_both(window: PlayerWindowHandle, cx: &mut VisualTestContext) {
    for file in ["clip-languages.mkv", "clip.mp4"] {
        let block = open_in(window, &[file], cx);
        block.update(cx, |view, cx| {
            if file == "clip-languages.mkv" {
                assert!(view.select_track_number(TrackKind::Audio, Some(2), cx));
                view.set_audio_delay(Seconds(0.2), cx);
            }
            view.pause();
            view.seek(Seconds(1.0));
        });
        close_front(cx);
    }
}

#[gpui::test]
fn files_in_a_playlist_open_as_if_never_played_as_settings_say(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.autoplay = false;
            s.several_files = crate::settings::SeveralFiles::Playlist;
        });
    });
    let near = |(at, track, delay, counter): (f64, Option<usize>, f64, Option<String>)| {
        let tenths = |it: f64| (it * 10.0).round() / 10.0;
        (tenths(at), track, tenths(delay), counter)
    };
    let (one, two) = (Some("1 of 2".to_owned()), Some("2 of 2".to_owned()));
    let both = ["clip-languages.mkv", "clip.mp4"];

    // As Settings start: each where it was left, as it was set.
    leave_both(window, &mut cx);
    let block = open_in(window, &both, &mut cx);
    assert_eq!(
        near(as_opened(&block, &mut cx)),
        (1.0, Some(2), 0.2, one.clone())
    );
    next_in_playlist(&block, "clip.mp4", &mut cx);
    assert_eq!(near(as_opened(&block, &mut cx)).0, 1.0);
    close_front(&mut cx);

    // Not in a playlist: as if never played, the first and the rest.
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.resume_in_playlists = false));
    leave_both(window, &mut cx);
    let block = open_in(window, &both, &mut cx);
    assert_eq!(near(as_opened(&block, &mut cx)), (0.0, Some(1), 0.0, one));
    next_in_playlist(&block, "clip.mp4", &mut cx);
    assert_eq!(near(as_opened(&block, &mut cx)).0, 0.0);
    close_front(&mut cx);
    leave_both(window, &mut cx);
    let block = open_in(window, &["clip.mp4", "clip-languages.mkv"], &mut cx);
    next_in_playlist(&block, "clip-languages.mkv", &mut cx);
    assert_eq!(near(as_opened(&block, &mut cx)), (0.0, Some(1), 0.0, two));
    close_front(&mut cx);

    // Alone, each where it was left, as it was set, whatever Settings say
    // of playlists.
    leave_both(window, &mut cx);
    let block = open_in(window, &["clip-languages.mkv"], &mut cx);
    assert_eq!(near(as_opened(&block, &mut cx)), (1.0, Some(2), 0.2, None));
}

/// The block `window` has, once it has one and its file has opened or
/// failed to.
fn opened_or_failed(window: PlayerWindowHandle, cx: &mut VisualTestContext) -> Entity<Block> {
    let block = |cx: &TestAppContext| {
        window
            .read_with(cx, |player_window, _| {
                player_window.all_blocks().first().cloned()
            })
            .unwrap()
    };
    testing::wait_until(cx, |cx| {
        block(cx).is_some_and(|view| {
            view.read_with(cx, |view, _| {
                let player = view.player();
                (player.is_known() && player.subtitles_settled()) || player.error().is_some()
            })
        })
    });
    block(cx).unwrap()
}

#[gpui::test]
fn a_block_starts_fitting_as_settings_say_and_keeps_its_own_from_file_to_file(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.video_fit = VideoFit::Fill));
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx)
        })
        .unwrap();
    let block = opened(window, &mut cx);
    let fit = |cx: &VisualTestContext| block.read_with(cx, |view, _| view.fit());
    assert_eq!(fit(&cx), VideoFit::Fill, "as Settings say");

    block.update(&mut cx, |view, cx| view.set_fit(VideoFit::Fit, cx));
    block.update(&mut cx, |view, cx| {
        view.play_instead(fixture("clip-subs.mkv"), cx)
    });
    opened(window, &mut cx);
    assert_eq!(fit(&cx), VideoFit::Fit, "kept for the next file");
}

/// Tick `block` as its window does, the app's clock moving a `STEP` at a
/// time once it has what's due, until `done`: whether it was, in 10
/// seconds of it.
fn ticked_until(
    block: &Entity<Block>,
    cx: &mut VisualTestContext,
    mut done: impl FnMut(&Block) -> bool,
) -> bool {
    testing::play_until(cx, |cx| {
        block.update(cx, |view, cx| view.background_tick(cx));
        block.read_with(cx, |view, _| done(view))
    })
}

/// Tick `block` till it has the file it plays on to opened ahead and set to
/// run into, which it is not before that file is ready.
fn cued(block: &Entity<Block>, cx: &mut VisualTestContext) {
    let cued = ticked_until(block, cx, |view| {
        view.opened_ahead().is_some_and(|(_, player, cued)| {
            assert!(!cued || player.is_cued(), "not till it's ready");
            cued
        })
    });
    assert!(cued, "set to run into");
}

/// The file `block` opened ahead, ticked once, and whether it's set to run
/// into it.
pub(super) fn ahead(block: &Entity<Block>, cx: &mut VisualTestContext) -> Option<(Source, bool)> {
    block.update(cx, |view, cx| view.background_tick(cx));
    block.read_with(cx, |view, _| {
        let (source, _, cued) = view.opened_ahead()?;
        Some((source.clone(), cued))
    })
}

/// Play `block` till it plays `file`: whether its sound was run into.
fn played_on_to(block: &Entity<Block>, file: &str, cx: &mut VisualTestContext) -> bool {
    block.update(cx, |view, _| view.play());
    let on = ticked_until(block, cx, |view| {
        view.is_playing() && view.file() == Some(&fixture(file))
    });
    assert!(on, "it plays on to {file}");
    block.read_with(cx, |view, _| view.player().previous_serial().is_some())
}

/// A window whose blocks play files opened at once as a playlist, each
/// waiting as it opens.
fn in_playlists(cx: &mut TestAppContext) -> (PlayerWindowHandle, VisualTestContext) {
    let (window, mut cx) = testing::start(cx);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.autoplay = false;
            s.several_files = crate::settings::SeveralFiles::Playlist;
        });
    });
    (window, cx)
}

/// Two sound files, to play as a playlist.
const BOTH: [&str; 2] = ["tune.flac", "western-tags.wav"];

#[gpui::test]
fn a_sound_file_runs_straight_into_the_next_in_its_playlist(cx: &mut TestAppContext) {
    let (window, mut cx) = in_playlists(cx);
    let next = Source::File(fixture("western-tags.wav"));

    // Opened ahead, set to run into once it's ready, and run into.
    let block = open_in(window, &BOTH, &mut cx);
    cued(&block, &mut cx);
    assert_eq!(ahead(&block, &mut cx), Some((next.clone(), true)));
    // As loud, muted and fast as the block, as it's set.
    block.update(&mut cx, |view, cx| {
        view.set_volume(0.3);
        view.set_muted(true);
        view.set_speed(1.5, cx);
    });
    let set = |block: &Entity<Block>, cx: &mut VisualTestContext| {
        block.read_with(cx, |view, _| {
            let (_, player, _) = view.opened_ahead().expect("opened ahead");
            (player.volume(), player.is_muted(), player.speed())
        })
    };
    assert_eq!(set(&block, &mut cx), (0.3, true, 1.5));
    block.update(&mut cx, |view, cx| {
        view.set_muted(false);
        view.set_speed(1.0, cx);
    });
    assert_eq!(set(&block, &mut cx), (0.3, false, 1.0));
    assert!(played_on_to(&block, "western-tags.wav", &mut cx), "no gap");
    assert_eq!(block.read_with(&cx, |view, _| view.player().volume()), 0.3);
    assert_eq!(ahead(&block, &mut cx), None, "the last runs into nothing");
    close_front(&mut cx);
}

/// The file opened ahead has the effects of the one before it and its own,
/// as they're turned on and off.
#[gpui::test]
fn a_sound_file_run_into_has_the_effects_that_are_on(cx: &mut TestAppContext) {
    let (window, mut cx) = in_playlists(cx);
    let own = Effects {
        dialogue_boost: true,
        ..Effects::default()
    };
    let note = Note {
        file: fixture("western-tags.wav"),
        position: 0.0,
        duration: 10.0,
        kept: Kept {
            effects: Some(own),
            ..Kept::default()
        },
    };
    cx.update(|_, cx| progress::note(Some(note), true, cx));
    let block = open_in(window, &BOTH, &mut cx);
    let night = |on, cx: &mut VisualTestContext| {
        block.update(cx, |view, cx| view.turn_night_mode(|_| on, cx));
    };
    let next = |cx: &VisualTestContext| {
        block.read_with(cx, |view, _| {
            let (_, player, _) = view.opened_ahead().expect("opened ahead");
            player.effects()
        })
    };
    let both = Effects {
        night_mode: true,
        ..own
    };
    night(true, &mut cx);
    cued(&block, &mut cx);
    assert_eq!(next(&cx), both, "as it's opened");
    night(false, &mut cx);
    assert_eq!(next(&cx), own);
    night(true, &mut cx);
    assert_eq!(next(&cx), both);
    assert!(played_on_to(&block, "western-tags.wav", &mut cx), "no gap");
    assert_eq!(block.read_with(&cx, |view, _| view.effects()), both);
}

/// The file opened ahead is measured before it plays, so that it starts at the
/// same loudness.
#[gpui::test]
fn a_sound_file_run_into_is_as_loud_as_the_others_from_its_start(cx: &mut TestAppContext) {
    let (window, mut cx) = in_playlists(cx);
    let tone = |name, volume| {
        let volume = format!("volume={volume}");
        let sine = "sine=frequency=1000:duration=1";
        media(
            name,
            &["-f", "lavfi", "-i", sine, "-af", &volume, "-ac", "2"],
        )
    };
    // The files of a sine are at an eighth of full scale.
    let paths = vec![tone("ahead-loud.flac", 4), tone("ahead-quiet.flac", 1)];
    let block = open_paths_in(window, paths, &mut cx);
    block.update(&mut cx, |view, cx| view.turn_same_loudness(|_| true, cx));
    let ahead = |view: &Block| view.opened_ahead()?.1.info()?.loudness();
    let measured = ticked_until(&block, &mut cx, |view| ahead(view).is_some());
    assert!(measured, "before it plays");
    let (own, next) = block.read_with(&cx, |view, _| {
        let own = view.player().info().unwrap().loudness();
        let own = own.expect("the one that plays");
        // Each has its own to keep.
        let kept = [view.player(), view.opened_ahead().unwrap().1]
            .map(|player| player.measured().unwrap().loudness);
        assert_eq!(kept, [own, ahead(view).unwrap()]);
        (own, kept[1])
    });
    assert!((own - next - 12.04).abs() < 0.1, "{own} and {next}");
}

/// The next file, longer than what was queued of it as it was opened ahead,
/// plays to its end.
#[gpui::test]
fn a_sound_file_run_into_plays_to_its_end(cx: &mut TestAppContext) {
    let (window, mut cx) = in_playlists(cx);
    let block = open_in(window, &["tune.flac", "tone.m4a"], &mut cx);
    cued(&block, &mut cx);
    assert!(played_on_to(&block, "tone.m4a", &mut cx), "no gap");
    let out = testing::play_until(&mut cx, |cx| {
        block.read_with(cx, |view, _| view.player().has_played_out())
    });
    assert!(out, "it played out");
}

#[gpui::test]
fn what_a_sound_file_runs_into_is_let_go_of_as_it_moves_away(cx: &mut TestAppContext) {
    let (window, mut cx) = in_playlists(cx);
    let next = Source::File(fixture("western-tags.wav"));

    // Sought back once it ran on, what ran on stops, and it's opened
    // ahead again, waiting.
    let block = open_in(window, &BOTH, &mut cx);
    cued(&block, &mut cx);
    block.update(&mut cx, |view, _| view.play());
    // Before the block ticks, as it can go on to that file then.
    let ran_on = testing::mix_until(&mut cx, |cx| {
        block.read_with(cx, |view, _| {
            (view.opened_ahead()).is_some_and(|(_, player, _)| player.previous_serial().is_some())
        })
    });
    assert!(ran_on, "it ran on");
    block.update(&mut cx, |view, _| view.seek(Seconds(0.0)));
    block.update(&mut cx, |view, cx| view.background_tick(cx));
    let ran_into = block.read_with(&cx, |view, _| {
        (view.opened_ahead()).map(|(_, player, _)| player.previous_serial().is_some())
    });
    assert_ne!(ran_into, Some(true), "let go of");
    assert_eq!(
        ahead(&block, &mut cx).map(|(source, _)| source),
        Some(next.clone())
    );
    // Into another output, it's let go of, and opened again there.
    let mixer = Mixer::detached(48_000);
    block.update(&mut cx, |view, _| {
        view.play_into(Some(mixer.clone()), None, None)
    });
    let opened = block.read_with(&cx, |view, _| view.opened_ahead().is_some());
    assert!(!opened, "let go of");
    cued(&block, &mut cx);
    let there = block.read_with(&cx, |view, _| {
        let (_, player, _) = view.opened_ahead().expect("opened ahead");
        player.mixer().is_some_and(|its| Arc::ptr_eq(&its, &mixer))
    });
    assert!(there);
    // Another file played instead plays, not the one opened ahead.
    block.update(&mut cx, |view, cx| {
        view.play_instead(fixture("tone.m4a"), cx)
    });
    let playing = block.read_with(&cx, |view, _| view.player().source().clone());
    assert_eq!(playing, Source::File(fixture("tone.m4a")));
    close_front(&mut cx);
}

#[gpui::test]
fn a_sound_file_runs_into_the_next_only_as_settings_and_the_block_say(cx: &mut TestAppContext) {
    let (window, mut cx) = in_playlists(cx);
    let gapless = |on, cx: &mut VisualTestContext| {
        cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.gapless = on));
    };

    // Stayed on, or looping, it isn't.
    let block = open_in(window, &BOTH, &mut cx);
    assert!(ahead(&block, &mut cx).is_some());
    block.update(&mut cx, |view, cx| view.stay(cx));
    assert_eq!(ahead(&block, &mut cx), None, "stays");
    close_front(&mut cx);
    let block = open_in(window, &BOTH, &mut cx);
    assert!(ahead(&block, &mut cx).is_some());
    block.update(&mut cx, |view, _| view.set_looping(true));
    assert_eq!(ahead(&block, &mut cx), None, "loops");
    close_front(&mut cx);

    // Off, it opens as the first ends, as any file does.
    gapless(false, &mut cx);
    let block = open_in(window, &BOTH, &mut cx);
    assert_eq!(ahead(&block, &mut cx), None);
    assert!(!played_on_to(&block, "western-tags.wav", &mut cx));
    close_front(&mut cx);
    gapless(true, &mut cx);

    // Nor into a video, opened ahead and let go of once it's seen to be
    // one, which can be before the test looks.
    let block = open_in(window, &["tune.flac", "clip.mp4"], &mut cx);
    let video = Source::File(fixture("clip.mp4"));
    let let_go = ticked_until(&block, &mut cx, |view| view.let_go_ahead() == Some(&video));
    assert!(let_go, "opened ahead, then let go of");
    assert_eq!(ahead(&block, &mut cx), None);
    assert!(!played_on_to(&block, "clip.mp4", &mut cx));
    close_front(&mut cx);

    // Nor from one.
    let block = open_in(window, &["clip.mp4", "tune.flac"], &mut cx);
    assert_eq!(ahead(&block, &mut cx), None, "a video");
    close_front(&mut cx);

    // Nor while it casts.
    let fake = crate::cast::fake::FakeTarget::default();
    let tv = fake.add("Living Room", crate::cast::Shows::Video);
    cx.update(|_, cx| cx.set_global(crate::cast::Casting::local(vec![Arc::new(fake)])));
    let block = open_in(window, &BOTH, &mut cx);
    assert!(ahead(&block, &mut cx).is_some());
    block.update(&mut cx, |view, cx| view.cast_to(Some(tv), cx));
    assert_eq!(ahead(&block, &mut cx), None, "it casts");
    close_front(&mut cx);

    // Nor into a file that resumes partway.
    let alone = open_in(window, &["western-tags.wav"], &mut cx);
    alone.update(&mut cx, |view, _| view.seek(Seconds(0.1)));
    close_front(&mut cx);
    let block = open_in(window, &BOTH, &mut cx);
    assert_eq!(ahead(&block, &mut cx), None, "it resumes");
    assert!(!played_on_to(&block, "western-tags.wav", &mut cx));
}

/// A block tells whoever draws it as its change record changes, what the
/// menus show and events tell of it, as it ticks: once for each change,
/// whatever made it, and not while nothing changes.
#[gpui::test]
fn a_block_tells_once_each_change_to_its_record(cx: &mut TestAppContext) {
    use std::cell::Cell;
    use std::rc::Rc;

    type Change = Box<dyn Fn(&mut Block, &mut Context<Block>)>;

    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip-chapters.mkv")], cx)
        })
        .unwrap();
    let block = opened(window, &mut cx);
    block.update(&mut cx, |block, _| block.pause());
    // What it has to show is decoded, and what that says of the file told.
    testing::wait_until_caught_up(&mut cx, testing::STEP);
    let told = Rc::new(Cell::new(0));
    let heard = Rc::clone(&told);
    let _subscription = cx.update(|_, cx| {
        cx.subscribe(&block, move |_, event: &BlockEvent, _| {
            if matches!(event, BlockEvent::Changed) {
                heard.set(heard.get() + 1);
            }
        })
    });
    let ticked = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            testing::tick(window, cx);
            cx.run_until_parked();
        }
    };

    ticked(&mut cx);
    assert_eq!(told.get(), 0, "nothing changed");

    let changes: Vec<(&str, Change)> = vec![
        (
            "in another chapter",
            Box::new(|block, cx| block.go_to_chapter(1, cx)),
        ),
        (
            "in night mode",
            Box::new(|block, cx| block.turn_night_mode(|_| true, cx)),
        ),
        (
            "labeled",
            Box::new(|block, cx| block.set_label(Some("news".into()), cx)),
        ),
        ("quieter", Box::new(|block, _| block.set_volume(0.5))),
        ("muted", Box::new(|block, _| block.set_muted(true))),
        ("faster", Box::new(|block, cx| block.set_speed(1.5, cx))),
        ("looping", Box::new(|block, _| block.set_looping(true))),
        (
            "deinterlaced or not",
            Box::new(|block, cx| block.set_deinterlace_quietly(!block.deinterlaces(), cx)),
        ),
        (
            "without notes over its video",
            Box::new(|block, cx| {
                let shown = OverVideo {
                    notes: false,
                    ..block.over_video()
                };
                block.set_over_video(shown, cx);
            }),
        ),
        (
            "in a playlist",
            Box::new(|block, cx| {
                let more = vec![Source::File(fixture("clip.mp4"))];
                block.add_to_playlist(more, None, cx).detach();
            }),
        ),
    ];
    for (count, (change, make)) in (1..).zip(changes) {
        block.update(&mut cx, |block, cx| make(block, cx));
        ticked(&mut cx);
        assert_eq!(told.get(), count, "{change}, once");
    }
}

/// A block that plays to its end tells so, for another Plays casting here
/// to be told at once (`crate::receiving`), and then tells nothing more
/// while nothing changes.
#[gpui::test]
fn a_block_played_to_its_end_tells_so_then_nothing_more(cx: &mut TestAppContext) {
    use std::cell::RefCell;
    use std::rc::Rc;

    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx)
        })
        .unwrap();
    let block = opened(window, &mut cx);
    block.update(&mut cx, |block, _| block.pause());
    testing::wait_until_caught_up(&mut cx, testing::STEP);
    // Whether it had played out, as it told of each change.
    let told = Rc::new(RefCell::new(Vec::new()));
    let heard = Rc::clone(&told);
    let _subscription = cx.update(|_, cx| {
        cx.subscribe(&block, move |block, event: &BlockEvent, cx| {
            if matches!(event, BlockEvent::Changed) {
                let played_out = block.read(cx).player().has_played_out();
                heard.borrow_mut().push(played_out);
            }
        })
    });

    let end = block.read_with(&cx, |block, _| block.duration()).unwrap();
    block.update(&mut cx, |block, _| {
        block.seek(Seconds(end - 0.2));
        block.play();
    });
    let ended = testing::play_until(&mut cx, |cx| {
        block.read_with(cx, |block, _| block.player().has_played_out())
    });
    assert!(ended);
    testing::tick(window, &mut cx);
    cx.run_until_parked();
    assert_eq!(told.borrow().last(), Some(&true), "{:?}", told.borrow());
    let after = told.borrow().len();
    for _ in 0..3 {
        testing::tick(window, &mut cx);
        cx.run_until_parked();
    }
    assert_eq!(told.borrow().len(), after, "nothing more at its end");
}

/// A block whose file fails tells so, for another Plays casting here to be
/// told at once, and then tells nothing more while nothing changes.
#[gpui::test]
fn a_block_whose_file_fails_tells_so_then_nothing_more(cx: &mut TestAppContext) {
    use std::cell::RefCell;
    use std::rc::Rc;

    let (window, mut cx) = testing::start(cx);
    let at = media::testing::http::serve(fixture("clip.mp4").parent().unwrap().into(), None);
    let missing = Source::parse_url(&format!("http://{at}/none.mp4")).unwrap();
    // Whether its file had failed, as it told of each change.
    let told = Rc::new(RefCell::new(Vec::new()));
    let heard = Rc::clone(&told);
    // Heard from as it's made, before the window is drawn, which ticks it.
    let _made = cx.update(|_, cx| {
        cx.observe_new(move |_: &mut Block, _, cx| {
            let heard = Rc::clone(&heard);
            cx.subscribe_self(move |block, event: &BlockEvent, _| {
                if matches!(event, BlockEvent::Changed) {
                    heard.borrow_mut().push(block.player().error().is_some());
                }
            })
            .detach();
        })
    });
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_sources(vec![missing], cx)
        })
        .unwrap();
    let block = opened_or_failed(window, &mut cx);
    assert!(block.read_with(&cx, |block, _| block.player().error().is_some()));
    testing::tick(window, &mut cx);
    cx.run_until_parked();
    assert_eq!(told.borrow().last(), Some(&true), "{:?}", told.borrow());
    let after = told.borrow().len();
    for _ in 0..3 {
        testing::tick(window, &mut cx);
        cx.run_until_parked();
    }
    assert_eq!(told.borrow().len(), after, "nothing more once failed");
}
