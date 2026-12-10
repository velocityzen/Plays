//! Files put in `ignore/`.

use std::time::Duration;

use super::picture::Picture;
use super::player::PlayerOptions;
use super::still;
use super::tests::{cover_size, options, picture_in, wait_until};

use super::audio::Mixer;
use super::player::Player;
use super::source::Source;

#[test]
fn sound_shows_a_cover_ffmpeg_passes_over_in_its_tags_before_the_one_beside_it() {
    // Its JPEG, 500 by 500, tagged as of type 0, which FFmpeg passes over.
    let Some(tagged) = crate::testing::ignored("01 Рэп больше не кал.m4a") else {
        return;
    };
    let beside = picture_in("cover-tag", "cover.png", "64x48");
    let path = beside.with_file_name("song.m4a");
    std::fs::copy(tagged, &path).unwrap();
    let mut player = Player::open(
        Source::File(path),
        Some(Mixer::detached(48_000)),
        options(false, false),
    );
    assert_eq!(cover_size(&mut player), Some((500, 500)));
}

#[test]
fn prores_4444s_alpha_is_kept_in_the_frame_shown_and_its_screenshot() {
    // FFmpeg's sample: a 4444 frame mostly clear, partly opaque.
    let Some(path) = crate::testing::ignored("prores/prores4444_with_transparency.mov") else {
        return;
    };
    let clear_and_opaque = |alpha: &[u16]| {
        alpha.contains(&0)
            && alpha.contains(&u16::MAX)
            && alpha.iter().any(|&a| a > 0 && a < u16::MAX)
    };
    // Decoded on the CPU, and where it can be on the GPU, which keeps
    // Y'CbCr surfaces without alpha.
    for hardware_decoding in [false, true] {
        let source = Source::File(path.clone());
        let mut player = Player::open(
            source.clone(),
            None,
            PlayerOptions {
                hardware_decoding,
                ..options(false, false)
            },
        );
        assert!(wait_until(Duration::from_secs(10), || {
            player.tick();
            player.frame().is_some()
        }));
        let info = player.info().unwrap();
        assert!(info.alpha, "said, hardware {hardware_decoding}");
        let frame = player.frame().unwrap();
        assert!(matches!(frame, Picture::Image(_)), "in memory, with alpha");
        let shown = still::shown(&frame, false).unwrap();
        assert!(
            shown.alpha.as_deref().is_some_and(clear_and_opaque),
            "shown, hardware {hardware_decoding}"
        );
        let timestamp = player.frame_timestamp().unwrap();
        let shot = still::grab(&source, None, info.video_track.unwrap(), timestamp, false).unwrap();
        assert!(shot.alpha.as_deref().is_some_and(clear_and_opaque));
        assert_eq!((shot.width, shot.height), (shown.width, shown.height));
    }
    // ProRes 422 has none.
    let Some(path) = crate::testing::ignored("prores/Sequence_1-Apple_ProRes_422.mov") else {
        return;
    };
    let source = Source::File(path);
    let mut player = Player::open(source.clone(), None, options(false, false));
    assert!(wait_until(Duration::from_secs(10), || {
        player.tick();
        player.frame().is_some()
    }));
    let info = player.info().unwrap();
    assert!(!info.alpha);
    let timestamp = player.frame_timestamp().unwrap();
    let shot = still::grab(&source, None, info.video_track.unwrap(), timestamp, false).unwrap();
    assert_eq!(shot.alpha, None);
}

/// A ProRes sample in `ignore/prores`, the size it shows at, whether it's
/// HDR, whether its alpha says anything (an opaque 4444's doesn't), and
/// how many frames it has, where few.
struct Sample {
    name: &'static str,
    size: (u32, u32),
    hdr: bool,
    clear: bool,
    frames: Option<u64>,
}

/// An SDR sample with no alpha.
const fn sample(name: &'static str, size: (u32, u32), frames: Option<u64>) -> Sample {
    Sample {
        name,
        size,
        hdr: false,
        clear: false,
        frames,
    }
}

/// FFmpeg's samples, Apple's among them, ARRI's 4444 XQ, 4K 4444 with
/// alpha, 4K HDR10 in Matroska, and Filmplusgear's RAW.
const PRORES: [Sample; 12] = [
    // Developed as HDR, cropped as its header says, not the 4112×2176 its
    // stream says.
    Sample {
        hdr: true,
        ..sample(
            "Filmplusgear-ProRes-RAW-testfiles-6.mov",
            (4096, 2160),
            None,
        )
    },
    // 4K 4444 at 30 frames a second, gold text over nothing.
    Sample {
        clear: true,
        ..sample("200818_LoopAlphaTheEndGoldText.mov", (3840, 2160), None)
    },
    // Its header's matrix R'G'B', its primaries and transfer 0.
    sample("M001C007_161207_R00H.mov", (2048, 858), None),
    sample("Sequence_1-Apple_ProRes_422.mov", (1920, 1080), Some(2)),
    sample("Sequence_1-Apple_ProRes_422_HQ.mov", (1920, 1080), Some(2)),
    sample("Sequence_1-Apple_ProRes_422_LT.mov", (1920, 1080), Some(2)),
    sample(
        "Sequence_1-Apple_ProRes_422_Proxy.mov",
        (1920, 1080),
        Some(2),
    ),
    sample(
        "Sequence_1-Apple_ProRes_with_Alpha.mov",
        (1920, 1080),
        Some(2),
    ),
    sample("color-tags-fallback.mov", (16, 16), Some(2)),
    // Interlaced PAL, its pixels 16:15, which VideoToolbox can take but
    // fail to decode.
    sample("gray.mov", (768, 576), Some(2)),
    Sample {
        clear: true,
        ..sample("prores4444_with_transparency.mov", (1920, 1080), Some(1))
    },
    // HDR10 said in its Matroska Colour alone, no fourcc.
    Sample {
        hdr: true,
        ..sample("strobe_scientist.mkv", (3840, 2160), None)
    },
];

/// Every ProRes sample shows, decoded on the CPU and where it can be on
/// the GPU, at its size, HDR where it is, with alpha where it has some, as
/// does its screenshot, which is as bright as what shows; every frame of a
/// short one is shown, the first too where the GPU fails at it; and, on a
/// Mac, the GPU's pictures are the CPU's.
#[test]
fn every_prores_sample_shows_on_the_gpu_and_the_cpu_alike() {
    let mut shown_by_each = Vec::new();
    for Sample {
        name,
        size,
        hdr,
        clear,
        frames,
    } in PRORES
    {
        let Some(path) = crate::testing::ignored(&format!("prores/{name}")) else {
            continue;
        };
        let (mut stills, mut firsts) = (Vec::new(), Vec::new());
        for hardware_decoding in [false, true] {
            let mut player = Player::open(
                Source::File(path.clone()),
                None,
                PlayerOptions {
                    hardware_decoding,
                    ..options(frames.is_some(), false)
                },
            );
            let on = format!("{name}, hardware {hardware_decoding}");
            assert!(
                wait_until(Duration::from_secs(15), || {
                    player.tick();
                    player.frame().is_some() || player.error().is_some()
                }),
                "{on}: nothing shown"
            );
            assert_eq!(player.error(), None, "{on}");
            assert_eq!(player.info().unwrap().video_size, Some(size), "{on}");
            let frame = player.frame().unwrap();
            // Linux hands the GPU 4:2:0's planes alone, and tone maps the
            // rest on the CPU.
            #[cfg(target_os = "macos")]
            assert_eq!(
                still::shown(&frame, true).unwrap().hdr.is_some(),
                hdr,
                "{on}"
            );
            let shown = still::shown(&frame, false).unwrap();
            assert_eq!((shown.width, shown.height), size, "{on}");
            assert_eq!(shown.alpha.is_some(), clear, "{on}");
            firsts.push(player.frame_timestamp());
            if !hardware_decoding {
                let info = player.info().unwrap();
                let (track, timestamp) = (info.video_track.unwrap(), player.frame_timestamp());
                let source = Source::File(path.clone());
                let grab = |keep_hdr| {
                    still::grab(&source, None, track, timestamp.unwrap(), keep_hdr).unwrap()
                };
                let kept = grab(true);
                let screenshot = format!("{name}: its screenshot");
                assert_eq!((kept.width, kept.height), size, "{screenshot}");
                assert_eq!(kept.hdr.is_some(), hdr, "{screenshot}");
                assert_eq!(kept.alpha.is_some(), clear, "{screenshot}");
                // As bright as what shows, HDR tone mapped alike.
                let (seen, shot) = (brightness(&shown), brightness(&grab(false)));
                assert!(
                    (seen - shot).abs() < 2.0,
                    "{name}: shows at {seen:.1}, its screenshot at {shot:.1}"
                );
            }
            if let Some(frames) = frames {
                assert!(
                    wait_until(Duration::from_secs(10), || {
                        player.tick();
                        player.has_played_out()
                    }),
                    "{on}: not played out"
                );
                // The first, shown as it opens, isn't counted.
                let stats = player.stats();
                assert_eq!((stats.shown, stats.dropped), (frames - 1, 0), "{on}");
            }
            stills.push(shown);
        }
        assert_eq!(firsts[0], firsts[1], "{name}: the first frames shown");
        shown_by_each.push((name, stills));
    }
    #[cfg(target_os = "macos")]
    gpu_shows_as_cpu(&shown_by_each);
}

/// How bright `still` is, its channels' mean, 0 to 255.
fn brightness(still: &still::Still) -> f64 {
    let sum: f64 = still.pixels.iter().flatten().map(|&c| f64::from(c)).sum();
    sum / (still.pixels.len() * 3) as f64 / 257.0
}

/// Whether the GPU shows each sample as the CPU does, `shown_by_each`
/// being its name and the stills of each, the CPU's first.
#[cfg(target_os = "macos")]
fn gpu_shows_as_cpu(shown_by_each: &[(&str, Vec<still::Still>)]) {
    let mut failed = Vec::new();
    for (name, stills) in shown_by_each {
        let [cpu, gpu] = &stills[..] else {
            continue;
        };
        let (mean, p90) = super::tests::block_differences(
            cpu.width as usize,
            cpu.height as usize,
            levels(gpu),
            levels(cpu),
        );
        if !(mean < 1.5 && p90 < 3.0) {
            failed.push(format!(
                "{name}: the GPU's and the CPU's differ by {mean:.2} levels on average, {p90:.2} at the 90th percentile"
            ));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// `still`'s channel `c` at `x`, `y`, 0 to 255.
#[cfg(target_os = "macos")]
fn levels(still: &still::Still) -> impl Fn(usize, usize, usize) -> f64 + '_ {
    let width = still.width as usize;
    move |x, y, c| f64::from(still.pixels[y * width + x][c]) / 257.0
}

/// ProRes in Matroska, which tags it with no fourcc, decodes on the GPU as
/// ProRes in QuickTime does.
#[test]
fn prores_in_matroska_decodes_where_prores_in_quicktime_does() {
    let (Some(mkv), Some(mov)) = (
        crate::testing::ignored("prores/strobe_scientist.mkv"),
        crate::testing::ignored("prores/Sequence_1-Apple_ProRes_422_HQ.mov"),
    ) else {
        return;
    };
    let decoded_on = |path| {
        let mut player = Player::open(
            Source::File(path),
            None,
            PlayerOptions {
                hardware_decoding: true,
                ..options(false, false)
            },
        );
        assert!(wait_until(Duration::from_secs(15), || {
            player.tick();
            player.frame().is_some()
        }));
        player.info().unwrap().hardware
    };
    assert_eq!(decoded_on(mkv), decoded_on(mov));
}

/// Subtitles sped up are read whole, as what shows over a picture was sent
/// with one up to a minute sooner or later.
#[test]
fn shows_sped_up_subtitles_sent_long_before_the_picture_they_show_over() {
    use std::sync::atomic::AtomicBool;

    use super::external;
    use super::fitting::{Speed, speeds};
    use super::tests::{subtitle_text, subtitles_at};
    use super::tracks::TrackKind;

    let Some(path) = crate::testing::ignored("Neon Genesis Evangelion 01.mkv") else {
        return;
    };
    // Its English subtitles: a line over a second long, 20 minutes in.
    let video = external::Video::default();
    let lines = external::lines((&path, 14), &video, 0.0, &AtomicBool::new(false)).unwrap();
    let &(start, _) = lines
        .iter()
        .find(|&&(start, end)| start > 1200.0 && end - start > 1.2)
        .unwrap();
    let mut player = Player::open(Source::File(path), None, options(false, false));
    assert!(wait_until(Duration::from_secs(10), || {
        player.tick();
        player.frame_pts().is_some()
    }));
    player.select_track(TrackKind::Subtitle, Some(14));
    let at = (start * 25.0).round() / 25.0 + 0.6;
    player.seek(at);
    let shows = wait_until(Duration::from_secs(10), || {
        player.tick();
        !subtitle_text(&player).is_empty()
    });
    assert!(shows, "nothing at {at}");
    let line = subtitle_text(&player);
    let line: Vec<&str> = line.iter().map(String::as_str).collect();

    // Timed for 25 frames a second, it shows 50 seconds later.
    let speed = speeds()
        .into_iter()
        .find(|speed| {
            matches!(
                speed,
                Speed::Rates {
                    from: "25",
                    to: "23.976",
                    ..
                }
            )
        })
        .unwrap();
    player.set_subtitle_speed(speed);
    let later = at * speed.ratio();
    assert!(later - at > 50.0);
    assert_eq!(subtitles_at(&mut player, later, &line), line);
}
