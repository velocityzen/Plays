use std::path::PathBuf;

use super::*;
use crate::testing::fixture;
use hdr::ActiveArea;
use media::Orientation;
use media::details::VideoDetails;
use media::framing::{ASPECT_RATIOS, BARS_CUT, CROPS};
use media::tracks::{FileStream, Track};

/// A video the file says to turn a quarter clockwise, sent with
/// `transfer`.
fn sideways(transfer: Option<&'static str>) -> MediaInfo {
    MediaInfo {
        has_video: true,
        orientation: Orientation::new(1, false),
        video_details: Some(VideoDetails {
            transfer,
            ..VideoDetails::default()
        }),
        ..MediaInfo::default()
    }
}

fn gamma(sdr_gamma: f32, hdr_gamma: f32) -> Settings {
    Settings {
        sdr_gamma,
        hdr_gamma,
        ..Settings::default()
    }
}

#[test]
fn adjusts_the_picture_there_as_it_shows_here() {
    let info = sideways(None);
    let plain = gamma(1.0, 1.0);
    assert_eq!(
        picture_adjustments(&Adjustments::default(), &info, &plain, None),
        None,
        "as the file is, the device turns it as the file says"
    );
    // Turned and mirrored after the file's own quarter turn.
    let adjusted = Adjustments {
        orientation: Orientation::new(1, true),
        aspect: Some(ASPECT_RATIOS[1]),
        crop: Some(CROPS[1]),
    };
    let there = picture_adjustments(&adjusted, &info, &plain, None).unwrap();
    let shown = adjusted.orientation.after(info.orientation);
    assert_eq!(
        (there.turns, there.mirrored),
        (shown.clockwise_turns(), shown.is_mirrored())
    );
    assert_eq!((there.turns, there.mirrored), (0, true));
    assert_eq!(there.aspect, Some(f64::from(4.0_f32 / 3.0)));
    assert_eq!(there.crop, Some(1.0));
    assert_eq!(there.gamma, 1.0);
}

/// Cutting the bars, a device is told to crop to the shape of the shot on
/// screen, turned as the file says; without bars, it's sent as it is.
#[test]
fn cuts_the_bars_there_to_the_shape_of_the_shot_on_screen() {
    let info = MediaInfo {
        video_size: Some((1920, 1080)),
        ..sideways(None)
    };
    let plain = gamma(1.0, 1.0);
    let cut = Adjustments {
        crop: Some(BARS_CUT),
        ..Adjustments::default()
    };
    // A 2.39:1 film in a 16:9 frame, on its side: 804 across, 1920 down.
    let film = ActiveArea::new([0, 0, 138, 138], [1920, 1080]);
    let there = picture_adjustments(&cut, &info, &plain, film).unwrap();
    let crop = there.crop.expect("a crop");
    assert!((crop - 804.0 / 1920.0).abs() < 1e-4, "{crop}");
    assert_eq!(there.turns, 1);
    // No bars on screen, or no size known: nothing to cut.
    assert_eq!(picture_adjustments(&cut, &info, &plain, None), None);
    assert_eq!(
        picture_adjustments(&cut, &sideways(None), &plain, film),
        None
    );
    // Mirrored too, it's sent mirrored, uncropped.
    let mirrored = Adjustments {
        orientation: Orientation::UPRIGHT.flipped_horizontally(),
        ..cut
    };
    let there = picture_adjustments(&mirrored, &info, &plain, None).unwrap();
    assert_eq!((there.mirrored, there.crop), (true, None));
}

#[test]
fn bends_the_picture_there_by_the_gamma_for_its_kind_of_video() {
    let settings = gamma(1.5, 0.8);
    let bent = |info: &MediaInfo| {
        picture_adjustments(&Adjustments::default(), info, &settings, None).map(|there| there.gamma)
    };
    assert_eq!(bent(&sideways(None)), Some(1.5));
    assert_eq!(bent(&sideways(Some("bt709"))), Some(1.5));
    assert_eq!(bent(&sideways(Some("smpte2084"))), Some(f64::from(0.8_f32)));
    assert_eq!(
        bent(&sideways(Some("arib-std-b67"))),
        Some(f64::from(0.8_f32))
    );
    // Dolby Vision profile 5, whose transfer says nothing, shows here as
    // HDR, reshaped.
    let mut profile_5 = sideways(None);
    profile_5.video_details.as_mut().unwrap().dolby_vision = true;
    assert_eq!(bent(&profile_5), Some(f64::from(0.8_f32)));
    // Turned as the file says once it is bent: the device is sent the
    // picture as it shows.
    let there = picture_adjustments(&Adjustments::default(), &sideways(None), &settings, None);
    assert_eq!(there.map(|there| there.turns), Some(1));
    // SDR at 1 isn't bent, whatever HDR's gamma.
    let sdr_only = gamma(1.0, 0.8);
    assert_eq!(
        picture_adjustments(&Adjustments::default(), &sideways(None), &sdr_only, None),
        None
    );
    // Sound has no picture to bend.
    let sound = MediaInfo {
        has_video: false,
        ..sideways(None)
    };
    assert_eq!(
        picture_adjustments(&Adjustments::default(), &sound, &settings, None),
        None
    );
}

/// PGS in English, track `index`, in `file` if it's beside the video.
fn pictures(index: usize, file: Option<FileStream>) -> Track {
    Track {
        index,
        kind: TrackKind::Subtitle,
        language: Some("eng".to_owned()),
        title: None,
        codec: "hdmv_pgs_subtitle".to_owned(),
        format: None,
        default: false,
        forced: false,
        hearing_impaired: false,
        file,
        class: None,
        captions: None,
    }
}

/// Text subtitles are drawn into a cast's video by the one typesetter the
/// app made, so the same ones chosen again are the same choice; with none
/// made, they aren't drawn in.
#[gpui::test]
fn text_subtitles_chosen_again_are_drawn_in_the_same(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| cx.set_global(Settings::default()));
    let words = Track {
        codec: "subrip".to_owned(),
        ..pictures(2, None)
    };
    let info = MediaInfo {
        tracks: vec![words],
        subtitle_track: Some(2),
        ..MediaInfo::default()
    };
    cx.update(|cx| {
        let none = subtitle_choice(&info, cx).expect("chosen");
        assert_eq!(none.text, None, "no typesetter");
        CastTypesetter::set("Helvetica".into(), cx);
        let chosen = subtitle_choice(&info, cx).expect("chosen");
        assert!(chosen.text.is_some(), "drawn in");
        assert_eq!(subtitle_choice(&info, cx), Some(chosen));
    });
}

#[gpui::test]
fn sends_bitmap_subtitles_forced_events_alone_as_they_show_here(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| cx.set_global(Settings::default()));
    let beside = FileStream {
        path: "film.sup".into(),
        stream: 0,
    };
    let showing = |index, forced| MediaInfo {
        tracks: vec![pictures(2, None), pictures(5, Some(beside.clone()))],
        subtitle_track: Some(index),
        forced_subtitles: forced,
        ..MediaInfo::default()
    };
    cx.update(|cx| {
        let sent = |info: MediaInfo| subtitle_choice(&info, cx).map(|choice| choice.source);
        assert_eq!(sent(showing(2, false)), Some(SubtitleSource::Track(2)));
        assert_eq!(sent(showing(2, true)), Some(SubtitleSource::Forced(2)));
        for forced in [false, true] {
            assert_eq!(
                sent(showing(5, forced)),
                Some(SubtitleSource::Bitmaps {
                    path: "film.sup".into(),
                    stream: 0,
                    forced,
                })
            );
        }
    });
}

#[test]
fn the_sound_playing_is_sent_but_a_files_the_media_has_none_of() {
    let sound = |index, file: Option<FileStream>| Track {
        kind: TrackKind::Audio,
        codec: "aac".to_owned(),
        ..pictures(index, file)
    };
    let file = FileStream {
        path: "/sounds/tone.m4a".into(),
        stream: 0,
    };
    let info = |audio_track| MediaInfo {
        tracks: vec![sound(1, None), sound(2, None), sound(3, Some(file.clone()))],
        audio_track,
        ..MediaInfo::default()
    };
    assert_eq!(
        pick(Some(&info(Some(2))), TrackKind::Audio),
        Pick::Stream(2)
    );
    assert_eq!(pick(Some(&info(Some(3))), TrackKind::Audio), Pick::Best);
    assert_eq!(pick(Some(&info(None)), TrackKind::Audio), Pick::Best);
    assert_eq!(pick(None, TrackKind::Audio), Pick::Best);
}

/// A block casting `clip.mp4` to a fake Plays called Den, paired with,
/// once it's loaded there.
struct CastToPlays {
    window: crate::player_window::PlayerWindowHandle,
    block: gpui::Entity<Block>,
    fake: peers::fake::Fake,
    pairings: std::sync::Arc<crate::cast::PlaysPairings>,
    paired: peers::Paired,
}

fn cast_to_plays(cx: &mut gpui::TestAppContext) -> (CastToPlays, gpui::VisualTestContext) {
    use std::sync::Arc;

    use peers::Capabilities;
    use peers::fake::{Fake, paired_with};

    use crate::cast::plays::PlaysTarget;
    use crate::cast::{AppPlaysPairings, Casting, PlaysPairings, Target};
    use crate::files::Folder;
    use crate::testing::{self, fixture};

    let (window, mut cx) = testing::start(cx);
    let fake = Fake::start();
    let pairings = Arc::new(PlaysPairings::load(&Folder::default(), None));
    let paired = paired_with(&fake);
    pairings.keep(fake.receiver().id(), "Den", &paired);
    let target = PlaysTarget::with(
        vec![fake.peer("Den", Capabilities::default())],
        Arc::clone(&pairings),
    );
    let den = target.devices().remove(0);
    cx.update(|_, cx| {
        cx.set_global(Casting::local(vec![Arc::new(target)]));
        cx.set_global(AppPlaysPairings(Arc::clone(&pairings)));
    });
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::all_started(window, 1, cx));
    let block = window
        .read_with(&cx, |player_window, _| player_window.players()[0].clone())
        .unwrap();
    block.update(&mut cx, |block, cx| block.cast_to(Some(den), cx));
    testing::wait_until(&mut cx, |cx| {
        testing::tick(window, cx);
        fake.played().loaded.is_some()
    });
    let cast = CastToPlays {
        window,
        block,
        fake,
        pairings,
        paired,
    };
    (cast, cx)
}

/// A Plays that forgets this one while cast to ends the cast, saying so,
/// and what pairing with it left goes, so casting to it asks for its PIN.
#[gpui::test]
fn a_plays_that_forgets_this_one_ends_the_cast_and_its_pairing_goes(cx: &mut gpui::TestAppContext) {
    use std::time::Duration;

    use crate::block::osd::Osd;
    use crate::testing;

    let (cast, mut cx) = cast_to_plays(cx);
    assert!(cast.fake.receiver().forget(&cast.paired.id));
    testing::wait_until(&mut cx, |cx| {
        cx.executor().advance_clock(Duration::from_secs(1));
        testing::tick(cast.window, cx);
        cast.block
            .read_with(cx, |block, _| block.casting().is_none())
    });
    let noted = cast.block.read_with(&cx, |block, _| {
        block.osd().map(|(osd, _)| match osd {
            Osd::Text(text) => text.to_string(),
            Osd::Reel(_) => String::new(),
        })
    });
    assert_eq!(noted.as_deref(), Some("Den forgot this Plays"));
    assert!(cast.pairings.receivers().is_empty());
}

/// The next file of a block cast to another Plays is cast there from the
/// same block, which it plays in the same block there: the device is left
/// as it is between them, not stopped. Stopped, it's stopped there.
#[gpui::test]
fn a_block_cast_to_a_plays_casts_its_next_file_there_as_the_same_block(
    cx: &mut gpui::TestAppContext,
) {
    use std::time::Duration;

    use peers::Command;

    use crate::testing::{self, fixture};

    let (cast, mut cx) = cast_to_plays(cx);
    let first = cast.fake.played().loaded.clone().unwrap();
    assert!(!first.cast.is_empty());
    cast.block.update(&mut cx, |block, cx| {
        block.play_instead(fixture("clip-subs.mkv"), cx)
    });
    testing::wait_until(&mut cx, |cx| {
        cx.executor().advance_clock(Duration::from_millis(50));
        testing::tick(cast.window, cx);
        let played = cast.fake.played();
        played
            .loaded
            .as_ref()
            .is_some_and(|next| next.url != first.url)
    });
    let played = cast.fake.played();
    assert_eq!(played.loaded.as_ref().unwrap().cast, first.cast);
    assert!(
        !played.commands.contains(&Command::Stop),
        "{:?}",
        played.commands
    );
    drop(played);

    cast.block
        .update(&mut cx, |block, cx| block.cast_to(None, cx));
    testing::wait_until(&mut cx, |cx| {
        testing::tick(cast.window, cx);
        cast.fake.played().commands.contains(&Command::Stop)
    });
}

/// A block cast to another Plays has it play at the block's speed, and
/// faster or slower as asked, its next file too, and step through frames:
/// what a device that plays at its own speed can't.
#[gpui::test]
fn a_block_cast_to_a_plays_has_it_play_at_its_speed_and_step_frames(cx: &mut gpui::TestAppContext) {
    use std::time::Duration;

    use peers::Command;

    use crate::block::Direction;
    use crate::testing::{self, fixture};

    let (cast, mut cx) = cast_to_plays(cx);
    let first = cast.fake.played().loaded.clone().unwrap();
    assert_eq!(first.speed, 1.0);
    cast.block.update(&mut cx, |block, cx| {
        block.change_speed(true, cx);
        block.step_frame(Direction::Backward, cx);
    });
    let faster = cast.block.read_with(&cx, |block, _| block.speed());
    assert_eq!(faster, 1.25);
    let told = |cx: &mut gpui::VisualTestContext, command: &Command| {
        testing::wait_until(cx, |cx| {
            testing::tick(cast.window, cx);
            cast.fake.played().commands.contains(command)
        });
    };
    told(&mut cx, &Command::Speed { speed: faster });
    told(&mut cx, &Command::Step { forward: false });

    cast.block.update(&mut cx, |block, cx| {
        block.play_instead(fixture("clip-subs.mkv"), cx)
    });
    testing::wait_until(&mut cx, |cx| {
        cx.executor().advance_clock(Duration::from_millis(50));
        testing::tick(cast.window, cx);
        let played = cast.fake.played();
        played
            .loaded
            .as_ref()
            .is_some_and(|next| next.url != first.url)
    });
    let next = cast.fake.played().loaded.clone().unwrap();
    assert_eq!(next.speed, faster, "the next file at it too");
    let speed = cast.block.read_with(&cx, |block, _| block.speed());
    assert_eq!(speed, faster, "and at it here");
}

/// What a TV is told to load as `file` is cast to it, once the block knows
/// its cover art.
fn loaded_on_a_tv(cx: &mut gpui::TestAppContext, file: PathBuf) -> crate::cast::target::Load {
    use std::sync::Arc;

    use crate::cast::fake::{Call, FakeTarget};
    use crate::cast::{Casting, Shows};
    use crate::testing;

    let (window, mut cx) = testing::start(cx);
    let fake = FakeTarget::default();
    let tv = fake.add("Living Room", Shows::Video);
    gpui::TestAppContext::update(&cx, |cx| {
        cx.set_global(Casting::local(vec![Arc::new(fake.clone())]))
    });
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![file], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::all_started(window, 1, cx));
    let block = window
        .read_with(&cx, |player_window, _| player_window.players()[0].clone())
        .unwrap();
    testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |block, _| block.player().cover_known())
    });
    block.update(&mut cx, |block, cx| block.cast_to(Some(tv.clone()), cx));
    let mut loaded = None;
    testing::wait_until(&mut cx, |_| {
        let screen = fake.screen(&tv);
        loaded = screen.lock().calls.iter().find_map(|call| match call {
            Call::Load(load) => Some(load.as_ref().clone()),
            _ => None,
        });
        loaded.is_some()
    });
    loaded.unwrap()
}

/// A song is cast as the song its tags say it is.
#[gpui::test]
fn a_song_is_cast_with_its_tags(cx: &mut gpui::TestAppContext) {
    let load = loaded_on_a_tv(cx, fixture("tune.flac"));
    assert!(load.sound);
    assert_eq!(
        load.tags,
        Tags {
            artist: Some("Plays".into()),
            album: Some("Fixtures".into()),
            album_artist: Some("Various Artists".into()),
            ..Tags::titled("Tone")
        }
    );
    assert_eq!(load.cover, None, "it has none");
}

/// A song is cast with the cover beside it, made what a device shows.
#[gpui::test]
fn a_song_is_cast_with_its_cover(cx: &mut gpui::TestAppContext) {
    let tiff = std::fs::read(media::testing::root().join("resources/macos/dmg-background.tiff"));
    let covered = media::testing::made::in_own_folder(
        &fixture("tone.m4a"),
        "cast-with-its-cover",
        &[("cover.tiff", tiff.unwrap())],
    );
    let cover = loaded_on_a_tv(cx, covered)
        .cover
        .expect("the one beside it");
    assert!(!cover.png);
    assert_eq!(cover.size, Some((600, 375)), "640 x 400, made smaller");
}

/// A video with no tags is cast by its file's name alone, and isn't sound.
#[gpui::test]
fn a_video_with_no_tags_is_cast_by_its_name(cx: &mut gpui::TestAppContext) {
    let load = loaded_on_a_tv(cx, fixture("clip.mp4"));
    assert!(!load.sound);
    assert_eq!(load.tags, Tags::titled("clip.mp4"));
}
