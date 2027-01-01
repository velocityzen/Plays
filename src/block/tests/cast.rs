use std::path::PathBuf;

use super::*;
use crate::block::block::effects::tests::playing;
use crate::cast::target::State;
use crate::testing::{fixture, silent_clip};
use crate::time::Seconds;
use hdr::ActiveArea;
use media::details::VideoDetails;
use media::framing::{ASPECT_RATIOS, BARS_CUT, CROPS};
use media::hdr::ColorFormat;
use media::picking::Wanted;
use media::probe::DolbyVision;
use media::tracks::{FileStream, Track};
use media::{Effects, Orientation};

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
        projection: None,
        colors: None,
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
    // It gets 360° video as it is.
    let projected = Adjustments {
        projection: Some(media::sphere::Projection::Full),
        ..Adjustments::default()
    };
    assert_eq!(picture_adjustments(&projected, &info, &plain, None), None);
}

/// Read as another color format, video is sent as that, and bent by the gamma
/// for that, not by the one for what its label says.
#[test]
fn video_read_as_another_color_format_goes_there_as_that() {
    let settings = gamma(1.5, 0.8);
    let (sdr, hdr) = (sideways(Some("bt709")), sideways(Some("smpte2084")));
    let sent = |colors, info: &MediaInfo, settings: &Settings| {
        let read_as = Adjustments {
            colors,
            ..Adjustments::default()
        };
        picture_adjustments(&read_as, info, settings, None).map(|there| (there.colors, there.gamma))
    };
    for info in [&sdr, &hdr] {
        for format in ColorFormat::ALL {
            let bent = f64::from(match format {
                ColorFormat::Sdr => settings.sdr_gamma,
                _ => settings.hdr_gamma,
            });
            assert_eq!(
                sent(Some(format), info, &settings),
                Some((Some(format), bent))
            );
            // With nothing else to do, for that alone.
            let plain = gamma(1.0, 1.0);
            assert_eq!(sent(Some(format), info, &plain), Some((Some(format), 1.0)));
        }
        assert_eq!(sent(None, info, &gamma(1.0, 1.0)), None);
    }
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
    profile_5.video_details.as_mut().unwrap().dolby_vision = Some(DolbyVision {
        name: "5".into(),
        profile: 5,
        level: 6,
        compatibility: 0,
        base_layer: true,
        enhancement_layer: false,
    });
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
        loudness: None,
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

/// Where the device takes no effects, the block says that they stay, but only
/// those that change something: a video without sound has none to change.
#[gpui::test]
fn only_effects_that_do_something_are_said_to_stay_here(cx: &mut gpui::TestAppContext) {
    let phase = Phase::On {
        draws_subtitles: true,
        adjusts_picture: true,
        deblocks: true,
        debands: true,
        delays_sound: true,
        changes_sound: false,
        skips_silence: false,
        serves: String::new(),
    };
    let files = [
        (
            fixture("tone.m4a"),
            vec![
                "The sound effects stay on this computer",
                "Skip Silence stays on this computer",
            ],
        ),
        (silent_clip(), Vec::new()),
    ];
    for (file, there) in files {
        let (block, mut cx) = playing(file, cx);
        block.update(&mut cx, |block, cx| {
            let effects = Effects {
                night_mode: true,
                skip_silence: true,
                ..Effects::default()
            };
            block.set_effects(effects, cx);
            assert_eq!(block.stays_here(&phase, cx), there);
        });
    }
}

/// The device plays a track of the media, so it is told how loud that one is:
/// not another track, and not a file beside the media.
#[test]
fn the_loudness_sent_is_that_of_the_medias_own_track_playing() {
    let sound = |index, loudness, file| Track {
        kind: TrackKind::Audio,
        loudness,
        ..pictures(index, file)
    };
    let beside = FileStream {
        path: "film.flac".into(),
        stream: 0,
    };
    let playing = |audio_track| MediaInfo {
        tracks: vec![
            sound(1, Some(-12.0), None),
            sound(2, None, None),
            sound(3, Some(-9.0), Some(beside.clone())),
        ],
        audio_track,
        ..MediaInfo::default()
    };
    let measured = Measured {
        track: 1,
        loudness: -12.0,
    };
    assert_eq!(loudness(&playing(Some(1))), Some(measured));
    for unknown in [Some(2), Some(3), Some(4), None] {
        assert_eq!(loudness(&playing(unknown)), None, "{unknown:?}");
    }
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
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    let block = window
        .read_with(&cx, |player_window, _| {
            player_window.all_blocks()[0].clone()
        })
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
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    let block = window
        .read_with(&cx, |player_window, _| {
            player_window.all_blocks()[0].clone()
        })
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

/// A block casting the first file of its playlist to a TV that can go on
/// to the next by itself, 100 s long there, at its start.
struct Playlist {
    window: crate::player_window::PlayerWindowHandle,
    block: gpui::Entity<Block>,
    fake: crate::cast::fake::FakeTarget,
    tv: Device,
}

impl Playlist {
    fn cast(
        cx: &mut gpui::TestAppContext,
        files: &[PathBuf],
        shows: Shows,
    ) -> (Self, gpui::VisualTestContext) {
        use std::sync::Arc;

        use crate::cast::fake::FakeTarget;
        use crate::settings::{Save, SeveralFiles};
        use crate::testing;

        let (window, mut cx) = testing::start(cx);
        let fake = FakeTarget::default();
        let tv = fake.add("Living Room", shows);
        fake.screen(&tv).lock().takes_next = true;
        cx.update(|_, cx| {
            Settings::update(cx, Save::Later, |s| {
                s.several_files = SeveralFiles::Playlist
            });
            cx.set_global(Casting::local(vec![Arc::new(fake.clone())]));
        });
        window
            .update(&mut cx, |player_window, _, cx| {
                player_window.open_paths(files.to_vec(), cx)
            })
            .unwrap();
        testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
        let block = window
            .read_with(&cx, |player_window, _| {
                player_window.all_blocks()[0].clone()
            })
            .unwrap();
        block.update(&mut cx, |block, cx| block.cast_to(Some(tv.clone()), cx));
        let playlist = Self {
            window,
            block,
            fake,
            tv,
        };
        // Its block isn't ticked before the TV says how long that is.
        testing::wait_until(&mut cx, |_| playlist.loaded().len() == 1);
        playlist.fake.screen(&playlist.tv).lock().status.duration = Some(Seconds(100.0));
        playlist.rounds(&mut cx);
        (playlist, cx)
    }

    /// Wait for the TV to be told to load a file for the `count`th time:
    /// what that is.
    fn loads(&self, cx: &mut gpui::TestAppContext, count: usize) -> crate::cast::target::Load {
        crate::testing::wait_until(cx, |cx| {
            // All that comes of what's known by now, as a player that
            // opens says what it knows, and nothing after that.
            self.rounds(cx);
            self.loaded().len() == count
        });
        self.loaded().pop().unwrap()
    }

    /// What it was told to load, in turn.
    fn loaded(&self) -> Vec<crate::cast::target::Load> {
        use crate::cast::fake::Call;

        let screen = self.fake.screen(&self.tv);
        let calls = &screen.lock().calls;
        (calls.iter())
            .filter_map(|call| match call {
                Call::Load(load) => Some(load.as_ref().clone()),
                _ => None,
            })
            .collect()
    }

    /// What it was told to play next, in turn: None for nothing.
    fn given(&self) -> Vec<Option<crate::cast::target::Load>> {
        use crate::cast::fake::Call;

        let screen = self.fake.screen(&self.tv);
        let calls = &screen.lock().calls;
        (calls.iter())
            .filter_map(|call| match call {
                Call::Next(next) => Some(next.as_deref().cloned()),
                _ => None,
            })
            .collect()
    }

    /// The TV says it's at `position`, and the block hears so.
    fn at(&self, cx: &mut gpui::VisualTestContext, position: f64) {
        self.fake.screen(&self.tv).lock().status.position = Seconds(position);
        self.rounds(cx);
    }

    /// The block hears what the TV does, and does what comes of it: twice,
    /// as what it asks then is done in the second.
    fn rounds(&self, cx: &mut gpui::TestAppContext) {
        for _ in 0..2 {
            cx.executor()
                .advance_clock(std::time::Duration::from_secs(1));
            cx.run_until_parked();
            crate::testing::tick(self.window, cx);
            cx.run_until_parked();
        }
    }

    /// Wait for the block to have the file it goes on to open and all that
    /// it's given with known, or for it to have none open.
    fn settled(&self, cx: &mut gpui::VisualTestContext) {
        crate::testing::wait_until(cx, |cx| {
            crate::testing::tick(self.window, cx);
            self.block.read_with(cx, |block, _| {
                block.opened_ahead().is_none_or(|(_, player, _)| {
                    player.error().is_some()
                        || (player.is_known() && player.subtitles_settled() && player.cover_known())
                })
            })
        });
        self.rounds(cx);
    }

    /// Wait for the TV to be told what to play next for the `count`th
    /// time, near the end of what it plays: the title of that.
    fn next(&self, cx: &mut gpui::VisualTestContext, count: usize) -> Option<String> {
        self.at(cx, 80.0);
        self.settled(cx);
        let mut given = self.titles_given();
        assert_eq!(given.len(), count, "{given:?}");
        given.pop().unwrap()
    }

    /// The titles of what it was told to play next, in turn: None for
    /// nothing.
    fn titles_given(&self) -> Vec<Option<String>> {
        (self.given().into_iter())
            .map(|next| next.map(|next| next.tags.title.unwrap()))
            .collect()
    }

    /// The TV goes on to what it was given by itself, and the block hears
    /// so.
    fn goes_on(&self, cx: &mut gpui::VisualTestContext) {
        self.fake.screen(&self.tv).lock().go_on();
        self.rounds(cx);
    }

    /// The file the block plays, and where that is, to 10 seconds: it
    /// moves on as it's asked.
    fn playing(&self, cx: &mut gpui::VisualTestContext) -> (String, f64) {
        self.block.read_with(cx, |block, _| {
            assert!(block.casting().is_some());
            let name = block.file().unwrap().file_name().unwrap();
            let place = (block.position() / 10.0).floor() * 10.0;
            (name.to_string_lossy().into_owned(), place)
        })
    }

    fn told_to_stop(&self) -> bool {
        use crate::cast::fake::Call;

        (self.fake.screen(&self.tv).lock().calls).contains(&Call::Stop)
    }
}

/// A TV is given the next file of a playlist before the one it plays ends,
/// and the block goes on to it with the TV, once, without giving it that
/// again: its name, its length, where it is, and the file after it.
#[gpui::test]
fn a_playlist_goes_on_with_a_tv_that_goes_on_by_itself(cx: &mut gpui::TestAppContext) {
    let files = ["clip.mp4", "clip-subs.mkv", "clip-chapters.mkv"].map(fixture);
    let (cast, mut cx) = Playlist::cast(cx, &files, Shows::Video);
    cast.at(&mut cx, 60.0);
    cast.settled(&mut cx);
    assert!(cast.given().is_empty(), "too early");

    assert_eq!(cast.next(&mut cx, 1).as_deref(), Some("clip-subs.mkv"));
    let next = cast.given().pop().unwrap().unwrap();
    assert_eq!((next.start, next.autoplay), (0.0, true));
    assert_eq!(cast.playing(&mut cx), ("clip.mp4".into(), 80.0));
    cast.rounds(&mut cx);
    assert_eq!(cast.given().len(), 1, "once");

    cast.goes_on(&mut cx);
    assert_eq!(cast.playing(&mut cx), ("clip-subs.mkv".into(), 0.0));
    cast.block.read_with(&cx, |block, _| {
        assert!(block.is_playing());
        assert_eq!(block.playlist_counter().as_deref(), Some("2 of 3"));
        assert_eq!(block.duration(), next.duration);
    });
    // Its length there is what the TV was told, 2 s: the last is next.
    cast.settled(&mut cx);
    let given = cast.given().pop().unwrap().unwrap();
    assert_eq!(given.tags.title.as_deref(), Some("clip-chapters.mkv"));
    cast.goes_on(&mut cx);
    assert_eq!(cast.playing(&mut cx).0, "clip-chapters.mkv");
    cast.settled(&mut cx);
    assert_eq!(cast.given().len(), 2, "nothing after the last");
    assert_eq!(cast.loaded().len(), 1);
    assert!(!cast.told_to_stop());

    // What's asked there now is of that file; played here again, it's from
    // there.
    cast.block.update(&mut cx, |block, _| {
        block.pause();
        block.seek(Seconds(1.0));
    });
    cast.rounds(&mut cx);
    let last = cast.fake.screen(&cast.tv).lock().calls.pop();
    assert_eq!(last, Some(crate::cast::fake::Call::Seek(1.0)));
    cast.block
        .update(&mut cx, |block, cx| block.cast_to(None, cx));
    cx.run_until_parked();
    assert!(cast.told_to_stop());
    cast.block.read_with(&cx, |block, _| {
        assert!(block.casting().is_none());
        assert_eq!(block.position(), 1.0);
    });
}

/// Ticked once the TV is known to have gone on, but before it's looked at,
/// the block goes on with it first: how far off the next file's end is
/// doesn't have the one opened ahead let go of, and opened anew.
#[gpui::test]
fn a_block_ticked_as_a_tv_goes_on_goes_on_first(cx: &mut gpui::TestAppContext) {
    let files = ["clip.mp4", "clip-subs.mkv"].map(fixture);
    let (cast, mut cx) = Playlist::cast(cx, &files, Shows::Video);
    cast.next(&mut cx, 1);
    {
        let screen = cast.fake.screen(&cast.tv);
        let mut screen = screen.lock();
        screen.next.as_mut().expect("given").duration = Some(100.0);
        screen.go_on();
    }
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    let on = |cx: &gpui::VisualTestContext| {
        cast.block
            .read_with(cx, |block, _| block.file() == Some(files[1].as_path()))
    };
    while !on(&cx) {
        assert!(cx.executor().tick(), "it goes on");
        crate::testing::tick(cast.window, &mut cx);
    }
    let known = (cast.block).read_with(&cx, |block, _| block.player().is_known());
    assert!(known, "it was open");
    cast.rounds(&mut cx);
    assert_eq!(cast.playing(&mut cx).0, "clip-subs.mkv");
    assert_eq!(cast.given().len(), 1, "nor is it given again");
    assert_eq!(cast.loaded().len(), 1);
}

/// The next file is opened ahead as its own label says, or as it was set to
/// be: not as the one before it is read. As that changes, it's opened and
/// given again.
#[gpui::test]
fn a_next_file_is_not_read_as_the_one_before_it(cx: &mut gpui::TestAppContext) {
    // This test's own, as it's held shut.
    let none: [(&str, &[u8]); 0] = [];
    let next = fixture("clip-subs.mkv");
    let next = media::testing::made::in_own_folder(&next, "cast-next-colors", &none);
    let files = [fixture("clip.mp4"), next.clone()];
    let (cast, mut cx) = Playlist::cast(cx, &files, Shows::Video);
    assert_eq!(cast.next(&mut cx, 1).as_deref(), Some("clip-subs.mkv"));
    // Open at once, it would be asked for along with nothing, and the TV is
    // told only the last of those.
    let opening = media::testing::held_media(next);
    cast.block.update(&mut cx, |block, cx| {
        assert!(block.opened_ahead().is_some());
        block.set_color_format(Some(ColorFormat::HdrP3), cx);
        assert!(block.opened_ahead().is_none(), "let go of");
    });
    cast.at(&mut cx, 80.0);
    let clip = || Some("clip-subs.mkv".to_owned());
    assert_eq!(cast.titles_given(), [clip(), None], "while it opens");
    opening.open();
    cast.settled(&mut cx);
    assert_eq!(cast.titles_given(), [clip(), None, clip()]);
    cast.goes_on(&mut cx);
    assert_eq!(cast.playing(&mut cx).0, "clip-subs.mkv");
    // Opened anew, as what was opened ahead was read as HDR.
    let settled = |cx: &gpui::TestAppContext| {
        (cast.block).read_with(cx, |block, _| block.player().frame().is_some())
    };
    crate::testing::wait_until(&mut cx, |cx| {
        crate::testing::tick(cast.window, cx);
        settled(cx)
    });
    cast.block.read_with(&cx, |block, _| {
        assert_eq!(block.adjustments().colors, None);
        assert_eq!(block.tone.colors(), None);
        assert_eq!(block.player().offered(), media::picture::Offered::Sdr);
    });
}

/// A next file that fails here, though what's in it is known, isn't given.
#[gpui::test]
fn a_tv_isnt_to_go_on_to_a_file_that_failed(cx: &mut gpui::TestAppContext) {
    let files = ["clip.mp4", "clip-subs.mkv"].map(fixture);
    let (cast, mut cx) = Playlist::cast(cx, &files, Shows::Video);
    // Near its end, nothing is opened ahead while it loops. Then the next
    // file fails as it's opened: a tick between would give it to the TV,
    // where it's known by then.
    cast.block
        .update(&mut cx, |block, _| block.set_looping(true));
    cast.at(&mut cx, 80.0);
    cast.block.update(&mut cx, |block, cx| {
        assert!(block.opened_ahead().is_none(), "it loops");
        block.set_looping(false);
        let next = Source::File(files[1].clone());
        let (wanted, effects) = (Wanted::default(), media::Effects::default());
        let options = block.options(&next, wanted, effects, false, cx);
        block.playback.open_next(&next, options);
        let player = block.playback.next_player().expect("just opened");
        player.fail("the drive went".into());
    });
    crate::testing::wait_until(&mut cx, |cx| {
        cast.block.read_with(cx, |block, _| {
            (block.opened_ahead()).is_none_or(|(_, player, _)| {
                player.info().is_some() && player.subtitles_settled() && player.cover_known()
            })
        })
    });
    let opened = |cx: &gpui::VisualTestContext| {
        cast.block
            .read_with(cx, |block, _| block.opened_ahead().is_some())
    };
    assert!(opened(&cx));
    cast.rounds(&mut cx);
    assert_eq!(cast.given(), []);
}

/// The file the TV went on from was played to its end, not left partway.
#[gpui::test]
fn the_file_a_tv_went_on_from_doesnt_resume(cx: &mut gpui::TestAppContext) {
    let files = ["clip.mp4", "clip-subs.mkv"].map(fixture);
    let (cast, mut cx) = Playlist::cast(cx, &files, Shows::Video);
    cast.at(&mut cx, 50.0);
    let place = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| {
            Settings::update(cx, crate::settings::Save::Later, |s| {
                s.resume_in_playlists = true
            });
            crate::progress::recall(&files[0], true, cx)
        })
    };
    cx.update(|_, cx| crate::progress::note(cast.block.read(cx).progress(cx), false, cx));
    assert!(place(&mut cx).is_some_and(|place| place >= 50.0));
    cast.next(&mut cx, 1);
    // The TV is halfway through the next one as the block hears of it.
    (cast.fake.screen(&cast.tv).lock().next.as_mut())
        .expect("given")
        .start = 1.0;
    cast.goes_on(&mut cx);
    assert_eq!(cast.playing(&mut cx).0, "clip-subs.mkv");
    assert_eq!(place(&mut cx), None);
}

/// The next episode in a folder is given the same way, delayed as the one
/// before, and nothing is served again as the block goes on to it.
#[gpui::test]
fn the_next_episode_goes_as_the_one_before_plays(cx: &mut gpui::TestAppContext) {
    let clip = std::fs::read(fixture("clip.mp4")).unwrap();
    let named = media::testing::made::in_own_folder(
        &fixture("clip.mp4"),
        "cast-episodes",
        &[("1.mp4", &clip), ("2.mp4", &clip)],
    );
    let [first, second] = ["1.mp4", "2.mp4"].map(|name| named.with_file_name(name));
    let (cast, mut cx) = Playlist::cast(cx, &[first], Shows::Video);
    cast.block.update(&mut cx, |block, cx| {
        block.set_audio_delay(Seconds(0.25), cx);
    });
    cast.rounds(&mut cx);
    let loads = cast.loaded().len();
    cast.fake.screen(&cast.tv).lock().status.duration = Some(Seconds(100.0));
    assert_eq!(cast.next(&mut cx, 1).as_deref(), Some("2.mp4"));
    let delay = |cx: &mut gpui::VisualTestContext| {
        cast.block.read_with(cx, |block, _| {
            (block.opened_ahead()).map(|(_, player, _)| player.audio_delay())
        })
    };
    assert_eq!(delay(&mut cx), Some(0.25));
    cast.goes_on(&mut cx);
    assert_eq!(cast.playing(&mut cx).0, "2.mp4");
    let block = cast.block.read_with(&cx, |block, _| {
        (block.file() == Some(&second), block.player().audio_delay())
    });
    assert_eq!(block, (true, 0.25));
    assert_eq!(cast.loaded().len(), loads, "served as it plays here");
}

/// A TV cast to again right as its cast ends plays on: the end of the cast
/// before doesn't stop the new one.
#[gpui::test]
fn a_tv_cast_to_again_at_once_plays(cx: &mut gpui::TestAppContext) {
    let (cast, mut cx) = Playlist::cast(cx, &[fixture("clip.mp4")], Shows::Video);
    for loads in 2..10 {
        cast.block.update(&mut cx, |block, cx| {
            block.cast_to(None, cx);
            block.cast_to(Some(cast.tv.clone()), cx);
        });
        cast.rounds(&mut cx);
        assert_eq!(cast.loaded().len(), loads);
        assert!(cast.block.read_with(&cx, |block, _| block.is_playing()));
    }
}

/// A TV is given nothing next while the block loops or stays on its file,
/// and what it was given is taken back.
#[gpui::test]
fn a_tv_isnt_to_go_on_where_the_block_doesnt(cx: &mut gpui::TestAppContext) {
    let files = ["clip.mp4", "clip-subs.mkv"].map(fixture);
    let (cast, mut cx) = Playlist::cast(cx, &files, Shows::Video);
    assert!(cast.next(&mut cx, 1).is_some());
    cast.block
        .update(&mut cx, |block, _| block.set_looping(true));
    assert_eq!(cast.next(&mut cx, 2), None, "loops");
    cast.block
        .update(&mut cx, |block, _| block.set_looping(false));
    assert!(cast.next(&mut cx, 3).is_some());
    cast.at(&mut cx, 20.0);
    assert_eq!(cast.given().len(), 4, "sought back");
    assert_eq!(cast.given().pop().unwrap(), None);
    assert!(cast.next(&mut cx, 5).is_some());
    cast.block.update(&mut cx, |block, cx| block.stay(cx));
    assert_eq!(cast.next(&mut cx, 6), None, "stays");
}

/// As what's next changes, the TV is given that: another file of the
/// playlist, or the same in another language. It's to go on to nothing while
/// that opens.
#[gpui::test]
fn a_tv_is_given_what_is_next_now(cx: &mut gpui::TestAppContext) {
    type Change = fn(&mut Block, &mut Context<Block>);
    let changes: [(&str, &[&str], Change); 2] = [
        (
            "cast-next-file",
            &["clip-subs.mkv", "clip.mp4"],
            |block, cx| {
                block.remove_from_playlist(&[2], cx);
            },
        ),
        ("cast-next-language", &["clip-subs.mkv"], |block, cx| {
            block.select_track(TrackKind::Subtitle, None, cx);
        }),
    ];
    for (folder, before, change) in changes {
        // This test's own, as it's held shut.
        let none: [(&str, &[u8]); 0] = [];
        let last = fixture("clip-languages.mkv");
        let last = media::testing::made::in_own_folder(&last, folder, &none);
        let mut files: Vec<PathBuf> = before.iter().map(|name| fixture(name)).collect();
        files.push(last.clone());
        let mut app = cx.clone();
        let (cast, mut cx) = Playlist::cast(&mut app, &files, Shows::Video);
        assert!(cast.next(&mut cx, 1).is_some());

        // Open at once, it would be asked for along with nothing, and the TV
        // is told only the last of those.
        let opening = media::testing::held_media(last);
        cast.block.update(&mut cx, change);
        cast.at(&mut cx, 80.0);
        assert_eq!(cast.titles_given()[1..], [None], "while it opens");
        opening.open();
        cast.settled(&mut cx);
        let last = Some("clip-languages.mkv".to_owned());
        assert_eq!(cast.titles_given()[1..], [None, last]);
    }
}

/// The file the TV is to go on to has the effects that are on then too.
#[gpui::test]
fn a_tv_is_given_the_next_file_again_as_effects_change(cx: &mut gpui::TestAppContext) {
    let files = ["clip.mp4", "clip-subs.mkv"].map(fixture);
    let (cast, mut cx) = Playlist::cast(cx, &files, Shows::Video);
    assert_eq!(cast.next(&mut cx, 1).as_deref(), Some("clip-subs.mkv"));
    let first = cast.given().pop().unwrap().unwrap();
    (cast.block).update(&mut cx, |block, cx| block.turn_night_mode(|_| true, cx));
    assert_eq!(cast.next(&mut cx, 2).as_deref(), Some("clip-subs.mkv"));
    let again = cast.given().pop().unwrap().unwrap();
    assert_ne!(again.url, first.url);
    // It goes on to that, and nothing is loaded again for the effect there.
    let loaded = cast.loaded().len();
    cast.goes_on(&mut cx);
    cast.settled(&mut cx);
    assert_eq!(cast.playing(&mut cx).0, "clip-subs.mkv");
    assert_eq!(cast.loaded().len(), loaded);
    (cast.block).read_with(&cx, |block, _| assert!(block.effects().night_mode));
}

/// The next file is given again once it's known how loud it is, if that
/// matters.
#[gpui::test]
fn a_tv_is_given_the_next_file_again_once_its_loudness_is_known(cx: &mut gpui::TestAppContext) {
    let files = ["clip.mp4", "clip-subs.mkv"].map(fixture);
    let (cast, mut cx) = Playlist::cast(cx, &files, Shows::Video);
    assert_eq!(cast.next(&mut cx, 1).as_deref(), Some("clip-subs.mkv"));
    let measured = cast.block.update(&mut cx, |block, cx| {
        let source = block.playback.next_source().unwrap().clone();
        let track = block.playback.next().unwrap().1.info().unwrap();
        let track = track.audio_track.unwrap();
        block.now_measured(
            &source,
            Measured {
                track,
                loudness: -10.0,
            },
            cx,
        );
        block.playback.next().unwrap().1.info().unwrap().loudness()
    });
    assert_eq!(measured, Some(-10.0));
    assert_eq!(cast.next(&mut cx, 2).as_deref(), Some("clip-subs.mkv"));
}

/// A speaker isn't asked for what the picture here does. While it's asked for
/// something, the picture waits.
#[gpui::test]
fn what_the_picture_does_is_not_asked_of_a_speaker(cx: &mut gpui::TestAppContext) {
    let (cast, mut cx) = Playlist::cast(cx, &[fixture("clip.mp4")], Shows::Sound);
    cast.at(&mut cx, 0.5);
    cast.at(&mut cx, 1.0);
    cast.block.update(&mut cx, |block, cx| {
        assert!(block.casts_sound_only());
        let moves = |block: &Block| block.playback.cast.as_ref().unwrap().link.is_moving();
        assert!(moves(block));
        block.shift_audio(Seconds(0.1), cx);
        block.rotate(1, cx);
        assert!(moves(block));
        block.turn_night_mode(|_| true, cx);
        assert!(!moves(block), "asked for the effect");
    });
}

/// Where the block's playlist changed just as the TV went on, the TV plays
/// what is next now; and where nothing is, the one before again, waiting.
#[gpui::test]
fn a_tv_that_went_on_to_what_isnt_next_now_is_given_what_is(cx: &mut gpui::TestAppContext) {
    let files = ["clip.mp4", "clip-subs.mkv", "clip-chapters.mkv"].map(fixture);
    for (files, plays, autoplay) in [
        (&files[..], "clip-chapters.mkv", true),
        (&files[..2], "clip.mp4", false),
    ] {
        let mut app = cx.clone();
        let (cast, mut cx) = Playlist::cast(&mut app, files, Shows::Video);
        assert!(cast.next(&mut cx, 1).is_some());
        cast.fake.screen(&cast.tv).lock().go_on();
        // Not heard there yet.
        cast.block.update(&mut cx, |block, cx| {
            block.remove_from_playlist(&[2], cx);
        });
        let load = cast.loads(&mut cx, 2);
        assert_eq!(load.tags.title.as_deref(), Some(plays));
        assert_eq!((load.start, load.autoplay), (0.0, autoplay));
        cast.rounds(&mut cx);
        assert_eq!(cast.playing(&mut cx).0, plays);
        assert_eq!(
            cast.block.read_with(&cx, |block, _| block.is_playing()),
            autoplay
        );
    }
}

/// A file that resumes partway, one with a picture for a speaker, one that
/// doesn't play and a TV that can't go on by itself: each next file is cast
/// as the one before ends, as it always was.
#[gpui::test]
fn what_cant_go_on_there_is_cast_once_the_one_before_ends(cx: &mut gpui::TestAppContext) {
    let nothing = media::testing::made::in_own_folder(
        &fixture("clip.mp4"),
        "goes-on-to-none",
        &[("no-video.mp4", b"nothing to play".to_vec())],
    );
    let no_video = nothing.with_file_name("no-video.mp4");
    let sound = fixture("tone.m4a");
    let cases = [
        ("partway", [fixture("clip.mp4"), fixture("clip-subs.mkv")]),
        ("a picture", [sound.clone(), fixture("clip.mp4")]),
        ("broken", [sound.clone(), no_video]),
        ("can't", [sound, fixture("tune.flac")]),
    ];
    for (why, files) in cases {
        let shows = match why {
            "a picture" => Shows::Sound,
            _ => Shows::Video,
        };
        let mut app = cx.clone();
        let (cast, mut cx) = Playlist::cast(&mut app, &files, shows);
        match why {
            "partway" => cx.update(|_, cx| {
                Settings::update(cx, crate::settings::Save::Later, |s| {
                    s.resume_in_playlists = true
                });
                let note = crate::progress::Note {
                    file: files[1].clone(),
                    position: 1.0,
                    duration: 2.0,
                    kept: crate::progress::Kept::default(),
                };
                crate::progress::note(Some(note), false, cx);
            }),
            "can't" => cast.fake.screen(&cast.tv).lock().takes_next = false,
            _ => {}
        }
        cast.at(&mut cx, 80.0);
        cast.settled(&mut cx);
        assert_eq!(cast.given(), [], "{why}");
        cast.fake.screen(&cast.tv).lock().status.state = State::Ended;
        if why == "broken" {
            continue;
        }
        let load = cast.loads(&mut cx, 2);
        let title = files[1].file_name().unwrap().to_string_lossy().into_owned();
        if why != "can't" {
            assert_eq!(load.tags.title, Some(title), "{why}");
        }
    }
}
