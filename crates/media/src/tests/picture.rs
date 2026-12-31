use std::collections::HashSet;
use std::sync::Mutex;

use super::*;

#[test]
fn rows_are_made_by_threads_kept_for_them() {
    let seen = Mutex::new(HashSet::new());
    for _ in 0..20 {
        let made = rows(4, 1024, |y, out: &mut [u8]| {
            seen.lock().unwrap().insert(thread::current().id());
            out.fill(y as u8);
        });
        assert!(
            made.chunks(4)
                .enumerate()
                .all(|(y, row)| row == [y as u8; 4])
        );
    }
    let threads = seen.into_inner().unwrap().len();
    let kept = pool().map_or(0, rayon::ThreadPool::current_num_threads);
    assert!(threads <= kept + 1, "{threads} threads for 20 frames");
}

#[test]
fn runs_over_a_last_row_shorter_than_the_rest() {
    // 200 rows of 3, in bands, the last only 1 long, as a frame's plane's
    // last row is.
    let mut pixels = vec![0u8; 3 * 199 + 1];
    let seen = Mutex::new(Vec::new());
    in_rows(&mut pixels, 3, |y, row| {
        seen.lock().unwrap().push((y, row.len()));
        row.fill(y as u8);
    });
    let mut seen = seen.into_inner().unwrap();
    seen.sort_unstable();
    let expected: Vec<_> = (0..200)
        .map(|y| (y, if y == 199 { 1 } else { 3 }))
        .collect();
    assert_eq!(seen, expected);
    assert!(
        pixels
            .chunks(3)
            .enumerate()
            .all(|(y, row)| row.iter().all(|&pixel| pixel == y as u8))
    );
}

#[test]
fn what_a_band_keeps_is_made_once_for_its_rows_in_order() {
    let mut pixels = vec![0u32; 2 * 1000];
    let made = Mutex::new(0);
    in_rows_with(
        &mut pixels,
        2,
        || {
            *made.lock().unwrap() += 1;
            Vec::new()
        },
        |kept: &mut Vec<usize>, y, row| {
            // Each band's rows one after another.
            assert!(
                kept.last().is_none_or(|&last| last + 1 == y),
                "{kept:?} {y}"
            );
            kept.push(y);
            row.fill(y as u32);
        },
    );
    let made = made.into_inner().unwrap();
    let bands = pool().map_or(1, rayon::ThreadPool::current_num_threads);
    assert!((1..=bands).contains(&made), "made {made} times");
    assert!(
        pixels
            .chunks(2)
            .enumerate()
            .all(|(y, row)| row == [y as u32; 2])
    );
}

#[test]
fn gamma_keeps_black_and_white() {
    for gamma in [0.5, 1.0, 1.4, 2.0] {
        let table = gamma_table(gamma);
        assert_eq!((table[0], table[255]), (0, 255));
    }
    assert_eq!(gamma_table(1.0), std::array::from_fn(|i| i as u8));
    // Above 1 lifts the middle, below 1 sinks it.
    assert!(gamma_table(1.5)[128] > 150);
    assert!(gamma_table(0.67)[128] < 100);
}

/// Blocks with a gamma in common look by it as it changes, each with a tone
/// mapping of its own; one with another gamma isn't changed.
#[test]
fn blocks_share_a_gamma_and_have_a_tone_of_their_own() {
    let gamma = Gamma::default();
    assert_eq!(gamma.get(), [1.0, 1.0], "pictures as they are");
    let [one, other] = [(); 2].map(|()| SharedTone::with_gamma(gamma.clone()));
    let apart = SharedTone::default();
    assert_eq!(
        [&one, &other, &apart].map(SharedTone::look),
        [Look::default(); 3]
    );

    gamma.set([1.25, 0.8]);
    one.set(Tone::Curve(ToneCurve::DolbyStatic));
    let tone = ToneMapping {
        own: false,
        curve: ToneCurve::DolbyStatic,
    };
    let look = one.look();
    assert_eq!((look.gamma, look.tone), ([1.25, 0.8], tone));
    assert_eq!((look.gamma_of(false), look.gamma_of(true)), (1.25, 0.8));
    assert_eq!(other.look().gamma, [1.25, 0.8]);
    assert_eq!(other.look().tone, ToneMapping::default());
    assert_eq!(apart.look(), Look::default());
}

/// A block's decoder threads have a clone of its tone: they convert as it
/// says, as that changes, and tell it what they convert.
#[test]
fn a_decoder_thread_has_its_blocks_tone_and_says_what_it_sees() {
    let block = SharedTone::default();
    assert_eq!(block.get(), Tone::Auto);
    let (decoder, picked) = (block.clone(), Tone::Curve(ToneCurve::Reinhard));
    let seen = thread::spawn(move || {
        let before = decoder.look().tone;
        decoder.set(picked);
        decoder.offer(Offered::DolbyVision);
        (before, decoder.look().tone)
    })
    .join()
    .unwrap();
    assert_eq!(seen, (Tone::Auto.mapping(), picked.mapping()));
    assert!(seen.0.own && !seen.1.own);
    assert_eq!(block.offered(), Offered::DolbyVision);
    assert_eq!(SharedTone::default().offered(), Offered::Sdr, "another's");
    block.forget_offered();
    assert_eq!(block.offered(), Offered::Sdr);
}

#[test]
fn a_blocks_tone_is_named_as_commands_and_settings_name_it() {
    for tone in Tone::all() {
        assert_eq!(Tone::from_key(tone.key()), Some(tone));
        assert_eq!(Tone::of_bits(tone.bits()), tone);
        let json = serde_json::to_string(&tone).unwrap();
        assert_eq!(json, format!("\"{}\"", tone.key()));
        assert_eq!(serde_json::from_str::<Tone>(&json).unwrap(), tone);
    }
    assert_eq!(Tone::all().count(), 5);
    assert_eq!(Tone::from_key("plays"), None);
    assert_eq!(Tone::from_key("video"), None, "Auto's old name");
    assert!(serde_json::from_str::<Tone>("\"reinhard-0.5\"").is_err());
    assert_eq!(Tone::of_bits(200), Tone::Auto);
    // The video's own falls back on BT.2390's.
    assert_eq!(
        Tone::Auto.mapping(),
        ToneMapping {
            own: true,
            curve: ToneCurve::Bt2390
        }
    );
}

/// H goes from a video's own curves through each of Plays' and back to
/// them; where it has none, its own is BT.2390's, which isn't gone through
/// twice; Shift+B goes the other way; SDR isn't tone mapped.
#[test]
fn h_goes_round_the_videos_own_and_plays_curves_and_shift_h_back() {
    let reinhard = Tone::Curve(ToneCurve::Reinhard);
    let bt2390 = Tone::Curve(ToneCurve::Bt2390);
    for offered in [Offered::Hdr10Plus, Offered::DolbyVision] {
        let cycle = Tone::cycle(offered);
        assert_eq!(cycle, Tone::all().collect::<Vec<_>>(), "{offered:?}");
        let mut tone = Tone::Auto;
        for (at, &expected) in cycle.iter().enumerate() {
            assert_eq!(tone, expected, "{offered:?} {at}");
            tone = tone.step(offered, false).unwrap();
        }
        assert_eq!(tone, Tone::Auto, "{offered:?}");
        assert_eq!(Tone::Auto.step(offered, true), Some(reinhard));
        assert_eq!(bt2390.step(offered, true), Some(Tone::Auto));
    }
    let cycle = Tone::cycle(Offered::Hdr);
    assert_eq!(cycle.len(), ToneCurve::ALL.len());
    assert_eq!(cycle[0], Tone::Auto);
    assert!(!cycle.contains(&bt2390));
    assert_eq!(bt2390.place(&cycle), Some(0));
    assert_eq!(
        Tone::Auto.step(Offered::Hdr, false),
        Some(Tone::Curve(ToneCurve::DolbyStatic))
    );
    assert_eq!(
        bt2390.step(Offered::Hdr, false),
        Tone::Auto.step(Offered::Hdr, false)
    );
    assert_eq!(Tone::Auto.step(Offered::Hdr, true), Some(reinhard));
    assert_eq!(reinhard.step(Offered::Hdr, false), Some(Tone::Auto));
    assert_eq!(Tone::cycle(Offered::Sdr), []);
    assert_eq!(Tone::Auto.step(Offered::Sdr, false), None);
    assert_eq!(reinhard.step(Offered::Sdr, true), None);
}

#[test]
fn the_reel_names_whose_curves_or_says_the_video_has_none() {
    let auto = |offered| Tone::Auto.label(offered);
    assert_eq!(auto(Offered::DolbyVision), "Auto (Dolby Vision)");
    assert_eq!(auto(Offered::Hdr10Plus), "Auto (HDR10+)");
    assert_eq!(auto(Offered::Hdr), "Auto (none, so BT.2390)");
    let reinhard = Tone::Curve(ToneCurve::Reinhard);
    assert_eq!(reinhard.label(Offered::DolbyVision), "Reinhard");
}

/// The color format is of one block, and each of its decoder threads has it;
/// one apart keeps its own as that changes, but shares all else.
#[test]
fn a_color_format_is_shared_by_a_blocks_threads_and_not_by_one_apart() {
    let block = SharedTone::default();
    assert_eq!((block.colors(), block.look().colors), (None, None));
    let decoder = block.clone();
    let apart = block.with_colors(Some(ColorFormat::Sdr));
    assert_eq!(block.colors(), None, "as it was");
    for colors in ColorFormat::ALL.map(Some).into_iter().chain([None]) {
        block.set_colors(colors);
        assert_eq!((decoder.colors(), decoder.look().colors), (colors, colors));
        assert_eq!(apart.colors(), Some(ColorFormat::Sdr));
    }
    block.set(Tone::Curve(ToneCurve::Reinhard));
    assert_eq!(apart.get(), block.get());
    assert_eq!(SharedTone::default().colors(), None, "another's");
}
