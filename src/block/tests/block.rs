use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::json;

use super::*;
use crate::api::{self, Invocation, Target};
use crate::media::framing::{ASPECT_RATIOS, CROPS};
use crate::media::tests::made::media;
use crate::media::tracks::TrackKind;
use crate::player_window::PlayerWindowHandle;
use crate::settings::Save;
use crate::testing::{self, fixture};

/// The block `window` has, once it has one and its file has opened.
fn opened(window: PlayerWindowHandle, cx: &mut VisualTestContext) -> Entity<Block> {
    let block = |cx: &TestAppContext| {
        window
            .read_with(cx, |player_window, _| {
                player_window.players().first().cloned()
            })
            .unwrap()
    };
    let known = testing::wait_until(cx, |cx| {
        block(cx).is_some_and(|view| view.read_with(cx, |view, _| view.player().is_known()))
    });
    assert!(known, "it opens");
    block(cx).unwrap()
}

#[gpui::test]
fn a_live_stream_is_recorded_to_seek_back_in_as_settings_say(cx: &mut TestAppContext) {
    use crate::media::tests::{http, stream_media};

    let (window, mut cx) = testing::start(cx);
    let addr = http::serve_live(stream_media().join("stream.ts"), 4.0);
    let live = || Source::parse_url(&format!("http://{addr}/live.ts")).unwrap();
    let recording = |megabytes, cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            Settings::update(cx, Save::Later, |s| s.live_recording_megabytes = megabytes)
        });
    };
    let seeks_back = |block: &Entity<Block>, cx: &mut VisualTestContext| {
        let known = testing::wait_until(cx, |cx| {
            block.read_with(cx, |view, _| view.player().is_known())
        });
        assert!(known, "it opens");
        block.read_with(cx, |view, _| {
            assert!(view.player().is_live());
            view.player().seeks_back()
        })
    };
    let players = |cx: &TestAppContext| {
        window
            .read_with(cx, |player_window, _| player_window.players())
            .unwrap()
    };
    let open = |cx: &mut VisualTestContext| {
        let before = players(cx).len();
        window
            .update(cx, |player_window, _, cx| {
                player_window.open_sources(vec![live()], cx)
            })
            .unwrap();
        let opened = testing::wait_until(cx, |cx| players(cx).len() > before);
        assert!(opened, "a block for it");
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
        view.set_crop(Some(CROPS[2]), cx);
        view.set_audio_delay(0.25, cx);
        view.set_subtitle_delay(-0.5, cx);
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
    let ready = testing::wait_until(cx, |cx| {
        block.read_with(cx, |view, _| {
            view.player().is_known() && view.knows_neighbors()
        })
    });
    assert!(ready, "it opens");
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
        view.set_audio_delay(0.25, cx);
        view.set_subtitle_delay(-0.5, cx);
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

/// Play `block` from just before its end, ticking it as its window does,
/// until `done`: whether it was, in time. A file it has just gone on to
/// may not have said how long it is yet.
fn play_out_until(
    block: &Entity<Block>,
    cx: &mut VisualTestContext,
    mut done: impl FnMut(&Block) -> bool,
) -> bool {
    let known = testing::wait_until(cx, |cx| {
        block.read_with(cx, |view, _| view.duration().is_some())
    });
    assert!(known, "its length is known");
    block.update(cx, |view, cx| {
        let duration = view.duration().expect("its length");
        view.seek_to(duration - 0.2, cx);
        view.play();
    });
    testing::wait_until(cx, |cx| {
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
    let known = testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |view, _| view.knows_neighbors())
    });
    assert!(known, "its folder is looked through");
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
    let known = testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |view, _| view.knows_neighbors())
    });
    assert!(known, "its folder is looked through");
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
            player_window.open_paths(vec![crate::media::tests::forced_media()], cx)
        })
        .unwrap();
    let block = opened(window, &mut cx);
    let shown = testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |view, _| view.shows_forced_alone())
    });
    assert!(shown, "nothing else shows, so the audio's pictures, forced");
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
    let all = (json!(false), json!(false), Some("All subtitles".to_owned()));
    let forced = (
        json!(true),
        json!(true),
        Some("Forced subtitles only".to_owned()),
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
        view.play_instead(crate::media::tests::forced_media(), cx)
    });
    let shown = testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |view, _| view.shows_subtitles())
    });
    assert!(shown);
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
/// the next, which plays, saying so.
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
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![broken, fixture("tone.m4a")], cx);
        })
        .unwrap();
    let block = opened_or_failed(window, &mut cx);
    let next = testing::wait_until(&mut cx, |cx| {
        block.update(cx, |view, cx| view.background_tick(cx));
        block.read_with(cx, |view, _| {
            view.is_playing() && view.file().and_then(Path::file_name) == Some("tone.m4a".as_ref())
        })
    });
    assert!(next, "the next plays: {:?}", playing_file(&block, &cx));
    assert_eq!(
        block.read_with(&cx, |view, _| view.noted()).as_deref(),
        Some("Couldn't play broken.mp4")
    );
}

/// Open `files` in `window`, as Settings say: the block they open in,
/// once its file has opened, the first block there.
fn open_in(
    window: PlayerWindowHandle,
    files: &[&str],
    cx: &mut VisualTestContext,
) -> Entity<Block> {
    let paths = files.iter().map(|file| fixture(file)).collect();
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
    let next = testing::wait_until(cx, |cx| {
        block.read_with(cx, |view, _| {
            view.player().is_known() && view.file().and_then(Path::file_name) == Some(file.as_ref())
        })
    });
    assert!(next, "{file} opens");
}

/// Leave clip-languages.mkv a second in, its second audio track playing,
/// heard 0.2 s late; and clip.mp4 a second in.
fn leave_both(window: PlayerWindowHandle, cx: &mut VisualTestContext) {
    for file in ["clip-languages.mkv", "clip.mp4"] {
        let block = open_in(window, &[file], cx);
        block.update(cx, |view, cx| {
            if file == "clip-languages.mkv" {
                assert!(view.select_track_number(TrackKind::Audio, Some(2), cx));
                view.set_audio_delay(0.2, cx);
            }
            view.pause();
            view.seek(1.0);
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
                player_window.players().first().cloned()
            })
            .unwrap()
    };
    let done = testing::wait_until(cx, |cx| {
        block(cx).is_some_and(|view| {
            view.read_with(cx, |view, _| {
                view.player().is_known() || view.player().error().is_some()
            })
        })
    });
    assert!(done, "it opens or fails");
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
