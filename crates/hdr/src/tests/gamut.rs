use super::*;
use crate::GRADED_WHITE_NITS;

/// Level 9's numbered P3, BT.709 and BT.2020.
pub(super) fn numbered(index: u8) -> Gamut {
    Gamut::of_level9(index, [[0; 2]; 3]).expect("numbered primaries")
}

/// P3's primaries, D65's white, as level 9's codes of primaries of its
/// own.
pub(super) fn p3_codes() -> [[i16; 2]; 3] {
    NUMBERED[0].map(|xy| xy.map(primaries_code))
}

/// `rgb`, linear BT.709 light relative to Dolby's 100-nit white, in ICtCp:
/// its intensity, chroma and hue.
pub(super) fn ictcp(rgb: [f32; 3]) -> [f32; 3] {
    let lms = by_rows(BT709_TO_LMS, rgb.map(|c| c * GRADED_WHITE_NITS)).map(nits_to_pq);
    let [intensity, ct, cp] = by_rows(LMS_TO_ICTCP, lms);
    [intensity, ct.hypot(cp), cp.atan2(ct)]
}

/// The linear BT.709 RGB of `rgb`, linear light in `from`'s primaries.
pub(super) fn in_bt709(from: Gamut, rgb: [f32; 3]) -> [f32; 3] {
    let to = inverse(from_bt709(from.chromaticities()).unwrap()).unwrap();
    by_rows64(to, rgb.map(f64::from)).map(|c| c as f32)
}

/// From BT.2100's LMS to the RGB of `gamut`'s primaries, by rows.
fn gamut_of(gamut: Gamut) -> [[f32; 3]; 3] {
    from_lms(from_bt709(gamut.chromaticities()).unwrap())
}

/// Each of a squeeze's table's steps: where it is in the table, its
/// intensity, and its hue's cosine and sine.
fn table_steps() -> impl Iterator<Item = (usize, f32, [f32; 2])> {
    (0..INTENSITIES * HUES).map(|at| {
        let intensity = (at / HUES) as f32 / (INTENSITIES - 1) as f32;
        let hue = (at % HUES) as f32 / HUES as f32 * std::f32::consts::TAU;
        (at, intensity, [hue.cos(), hue.sin()])
    })
}

/// The dimmest channel of `rgb` over its brightest.
fn dimmest_share(rgb: [f32; 3]) -> f32 {
    rgb[0].min(rgb[1]).min(rgb[2]) / rgb[0].max(rgb[1]).max(rgb[2])
}

#[test]
fn level_9s_numbers_are_dolbys_tools_primaries_and_any_other_none() {
    for index in 0..=8 {
        let gamut = Gamut::of_level9(index, [[1000; 2]; 3]).expect("numbered");
        assert_eq!((gamut.index(), gamut.own()), (index, None));
    }
    for index in 9..=254 {
        assert_eq!(Gamut::of_level9(index, p3_codes()), None, "{index}");
    }
    assert_eq!(numbered(0).chromaticities(), NUMBERED[0]);
    assert_eq!(numbered(2).chromaticities()[1], [0.170, 0.797]);
}

#[test]
fn primaries_of_its_own_are_read_as_codes_over_32767() {
    let own = Gamut::of_level9(255, p3_codes()).expect("P3's own");
    assert_eq!((own.index(), own.own()), (255, Some(p3_codes())));
    assert_eq!(p3_codes()[0], [22282, 10485]);
    for (read, p3) in own.chromaticities().iter().zip(NUMBERED[0]) {
        for (read, p3) in read.iter().zip(p3) {
            assert!((read - p3).abs() < 1.0 / 32767.0, "{read} for {p3}");
        }
    }
}

#[test]
fn primaries_of_its_own_that_make_no_gamut_are_none() {
    // Left 0, as FFmpeg leaves a block too short to have them.
    assert_eq!(Gamut::of_level9(255, [[0; 2]; 3]), None);
    // Two the same.
    let mut two = p3_codes();
    two[2] = two[1];
    assert_eq!(Gamut::of_level9(255, two), None);
    // All on a line.
    let line = [[10000, 10000], [12000, 12000], [14000, 14000]];
    assert_eq!(Gamut::of_level9(255, line), None);
    // D65's white outside them: three reds.
    let reds = [[22282, 10485], [21000, 10000], [21500, 11000]];
    assert_eq!(Gamut::of_level9(255, reds), None);
}

#[test]
fn a_screens_gamut_is_numbered_as_its_primaries_are() {
    for primaries in [Primaries::DisplayP3, Primaries::Bt709, Primaries::Bt2020] {
        let gamut = Gamut::of_screen(primaries);
        assert_eq!(gamut, numbered(primaries.index()));
        assert_eq!(gamut.screen_primaries(), Some(primaries));
    }
}

#[test]
fn primaries_of_their_own_are_a_screens_within_a_code_of_each_x_and_y() {
    let own = |codes| Gamut::of_level9(255, codes).expect("a gamut");
    for primaries in [Primaries::DisplayP3, Primaries::Bt709, Primaries::Bt2020] {
        let codes = Gamut::of_screen(primaries)
            .chromaticities()
            .map(|xy| xy.map(primaries_code));
        assert_eq!(own(codes).screen_primaries(), Some(primaries));
        // Each x and y a code off, as rounding another denominator to 32767
        // makes them.
        for (at, by) in (0..6).flat_map(|at| [(at, 1), (at, -1)]) {
            let mut near = codes;
            near[at / 2][at % 2] += by;
            assert_eq!(own(near).screen_primaries(), Some(primaries), "{at} {by}");
        }
        // Two codes off: another display's.
        let mut off = codes;
        off[1][0] += 2;
        assert_eq!(own(off).screen_primaries(), None);
    }
}

#[test]
fn primaries_dolbys_tools_number_past_2_are_no_screens() {
    for index in 3..=8 {
        assert_eq!(numbered(index).screen_primaries(), None, "{index}");
    }
    // Sony's S-Gamut, as primaries of its own.
    let s_gamut = NUMBERED[7].map(|xy| xy.map(primaries_code));
    let own = Gamut::of_level9(255, s_gamut).expect("a gamut");
    assert_eq!(own.screen_primaries(), None);
}

#[test]
fn a_gamut_that_fits_in_the_screens_squeezes_nothing() {
    assert_eq!(GamutSqueeze::new(numbered(1), Primaries::Bt709), None);
    assert_eq!(GamutSqueeze::new(numbered(1), Primaries::DisplayP3), None);
    assert_eq!(GamutSqueeze::new(numbered(0), Primaries::DisplayP3), None);
    assert_eq!(GamutSqueeze::new(numbered(2), Primaries::Bt2020), None);
    // DCI-P3's colors are P3's, its white aside.
    assert_eq!(GamutSqueeze::new(numbered(5), Primaries::DisplayP3), None);
    for (from, screen) in [
        (0, Primaries::Bt709),
        (2, Primaries::Bt709),
        (2, Primaries::DisplayP3),
        (6, Primaries::DisplayP3),
    ] {
        assert!(
            GamutSqueeze::new(numbered(from), screen).is_some(),
            "{from} into {screen:?}"
        );
    }
}

#[test]
fn a_squeeze_is_made_once_for_each_pair() {
    // A list of its own: other tests' pairs go through the process's.
    let mut kept = KeptSqueezes(Vec::new());
    let first = kept.squeeze(numbered(0), Primaries::Bt709).unwrap();
    let again = kept.squeeze(numbered(0), Primaries::Bt709).unwrap();
    assert!(Arc::ptr_eq(&first, &again));
    assert_eq!(
        Some(&*first),
        GamutSqueeze::new(numbered(0), Primaries::Bt709).as_ref()
    );
    // That a gamut fits is kept too.
    for _ in 0..2 {
        assert_eq!(kept.squeeze(numbered(1), Primaries::Bt709), None);
        assert_eq!(kept.0.len(), 2);
    }
    // Another gamut into the same screen, and the same into another.
    let wider = kept.squeeze(numbered(2), Primaries::Bt709).unwrap();
    assert_ne!(wider, first);
    assert_eq!(kept.squeeze(numbered(0), Primaries::DisplayP3), None);
    assert_eq!(kept.0.len(), 4);
}

#[test]
fn a_pair_past_the_most_kept_takes_the_oldests_place() {
    let mut pairs = (0..=8).flat_map(|index| {
        [Primaries::Bt709, Primaries::DisplayP3].map(|screen| (numbered(index), screen))
    });
    let mut kept = KeptSqueezes(Vec::new());
    let made: Vec<_> = (pairs.by_ref().take(KEPT_SQUEEZES))
        .map(|(from, screen)| ((from, screen), kept.squeeze(from, screen)))
        .collect();
    assert_eq!(kept.0, made);
    let (from, screen) = pairs.next().unwrap();
    let past = kept.squeeze(from, screen);
    assert_eq!(kept.0.len(), KEPT_SQUEEZES);
    assert_eq!(kept.0[..KEPT_SQUEEZES - 1], made[1..]);
    assert_eq!(kept.0[KEPT_SQUEEZES - 1], ((from, screen), past));
    // The oldest is made anew when it's asked for again, and is the same.
    let ((from, screen), oldest) = &made[0];
    let anew = kept.squeeze(*from, *screen);
    assert_eq!(anew, *oldest);
    assert!(!Arc::ptr_eq(&anew.unwrap(), oldest.as_ref().unwrap()));
}

#[test]
fn a_squeeze_kept_for_the_process_is_as_one_made_anew() {
    for (from, screen) in [(0, Primaries::Bt709), (1, Primaries::Bt709)] {
        assert_eq!(
            GamutSqueeze::of(numbered(from), screen).as_deref(),
            GamutSqueeze::new(numbered(from), screen).as_ref()
        );
    }
}

#[test]
fn colors_well_inside_the_screens_gamut_stay_as_they_are() {
    let squeeze = GamutSqueeze::new(numbered(0), Primaries::Bt709).unwrap();
    for rgb in [
        [0.0; 3],
        [1.0; 3],
        [0.18; 3],
        // Skin, sky and grass.
        [0.6, 0.4, 0.3],
        [0.3, 0.45, 0.7],
        [0.25, 0.5, 0.15],
    ] {
        assert_eq!(squeeze.squeezed(rgb, GRADED_WHITE_NITS), rgb);
    }
}

#[test]
fn the_mastering_displays_primaries_go_to_the_screens_edge_at_their_hue() {
    let squeeze = GamutSqueeze::new(numbered(0), Primaries::Bt709).unwrap();
    for primary in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] {
        let rgb = in_bt709(numbered(0), primary.map(|c| c * 0.8));
        let squeezed = squeeze.squeezed(rgb, GRADED_WHITE_NITS);
        let [intensity, chroma, hue] = ictcp(rgb);
        let [now, less, turned] = ictcp(squeezed);
        assert!((now - intensity).abs() < 1e-4, "{rgb:?} to {squeezed:?}");
        assert!((turned - hue).abs() < 1e-3, "{rgb:?} to {squeezed:?}");
        assert!(less < chroma, "{rgb:?} to {squeezed:?}");
        // At the edge, as far as the table's steps between hues go: P3's
        // red and green are out of BT.709's, and its blue is BT.709's.
        let dimmest = dimmest_share(squeezed);
        assert!(dimmest.abs() < 0.02, "{primary:?}: {squeezed:?}");
    }
}

#[test]
fn the_screens_primaries_keep_most_of_their_chroma_blue_as_red_and_green() {
    // The least of its chroma that each keeps, as bright as a screen's white
    // or down to 3% of it.
    for (from, screen, white, least) in [
        (0, Primaries::Bt709, 100.0, 0.88),
        (2, Primaries::Bt709, 100.0, 0.85),
        (2, Primaries::DisplayP3, 1000.0, 0.92),
    ] {
        let squeeze = GamutSqueeze::new(numbered(from), screen).unwrap();
        let mean = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|primary| {
            let kept: Vec<f32> = (0..=60)
                .map(|step| {
                    let nits = white * 10.0f32.powf(-step as f32 / 40.0);
                    let light = primary.map(|c| c * nits / GRADED_WHITE_NITS);
                    let rgb = in_bt709(Gamut::of_screen(screen), light);
                    let [_, chroma, _] = ictcp(rgb);
                    let [_, now, _] = ictcp(squeeze.squeezed(rgb, GRADED_WHITE_NITS));
                    let kept = now / chroma;
                    let of = format!("{primary:?} of {screen:?} from {from} at {nits} nits");
                    assert!(kept > least && kept < 1.001, "{of}: {kept}");
                    kept
                })
                .collect();
            kept.iter().sum::<f32>() / kept.len() as f32
        });
        let [red, green, blue] = mean;
        assert!(
            blue > red.min(green) - 0.02,
            "{from} into {screen:?}: {mean:?}"
        );
    }
}

#[test]
fn colors_past_the_screens_edge_come_inside_it() {
    let squeeze = GamutSqueeze::new(numbered(0), Primaries::Bt709).unwrap();
    // P3's secondaries and colors between, out of BT.709's gamut.
    for p3 in [
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 1.0],
        [1.0, 0.0, 1.0],
        [1.0, 0.5, 0.0],
        [0.0, 0.9, 0.2],
    ] {
        let rgb = in_bt709(numbered(0), p3.map(|c| c * 0.7));
        assert!(dimmest_share(rgb) < 0.0, "{p3:?} is out");
        let squeezed = squeeze.squeezed(rgb, GRADED_WHITE_NITS);
        assert!(dimmest_share(squeezed) > -0.02, "{p3:?}: {squeezed:?}");
    }
}

#[test]
fn a_cameras_blues_past_where_its_gamut_first_ends_come_into_the_screens() {
    // S-Gamut's and S-Gamut3.Cine's.
    for (from, screen, blue) in [
        (7, Primaries::Bt2020, [0.0, 0.25, 3.0]),
        (7, Primaries::Bt2020, [0.01, 0.25, 4.0]),
        (8, Primaries::Bt2020, [0.0, 0.125, 1.0]),
        (8, Primaries::Bt2020, [0.01, 0.16, 1.44]),
        (8, Primaries::DisplayP3, [0.0, 0.21875, 2.0]),
        (8, Primaries::DisplayP3, [0.0, 0.4225, 4.0]),
    ] {
        let rgb = in_bt709(numbered(from), blue);
        let [intensity, chroma, hue] = ictcp(rgb);
        let turn = [hue.cos(), hue.sin()];
        let theirs = gamut_of(numbered(from));
        // Its gamut ends well before it, and goes on again to it or past.
        let first = edge(&theirs, intensity, turn);
        assert!(first < chroma / 2.0, "{from} {blue:?}: {first}");
        let most = most_chroma(&theirs, intensity, turn, first);
        assert!(most > chroma - 1e-3, "{from} {blue:?}: {most}");
        let squeeze = GamutSqueeze::new(numbered(from), screen).unwrap();
        let squeezed = squeeze.squeezed(rgb, GRADED_WHITE_NITS);
        let dimmest = dimmest_share(by_rows(squeeze.to_screen, squeezed));
        assert!(
            dimmest > -0.01,
            "{from} {blue:?} into {screen:?}: {dimmest}"
        );
    }
}

#[test]
fn a_cameras_deepest_real_colors_come_into_the_screens() {
    // Sony's and ACES's, and ARRI's third wide gamut, by primaries of its own.
    let arris = [[0.684, 0.313], [0.221, 0.848], [0.0861, -0.102]];
    let arris = Gamut::of_level9(255, arris.map(|xy| xy.map(primaries_code))).unwrap();
    for from in [numbered(6), numbered(7), numbered(8), arris] {
        // The colors where one of BT.2100's LMS is 0, past which none is
        // real, go across the gamut between two of its sides, each a mix of
        // two of its primaries.
        let lms = [0, 1, 2]
            .map(|i| in_bt709(from, [0, 1, 2].map(|j| f32::from(i == j))))
            .map(|primary| by_rows(BT709_TO_LMS, primary));
        let mut deepest = Vec::new();
        for signal in 0..3 {
            let sides: Vec<[f32; 3]> = [(0, 1), (1, 2), (2, 0)]
                .into_iter()
                .filter(|&(a, b)| lms[a][signal] * lms[b][signal] < 0.0)
                .map(|(a, b)| {
                    let mut light = [0.0; 3];
                    light[a] = lms[b][signal].abs();
                    light[b] = lms[a][signal].abs();
                    light.map(|c| c / (light[a] + light[b]))
                })
                .collect();
            if let [one, other] = sides[..] {
                deepest.extend((0..=20).map(|step| {
                    let toward = step as f32 / 20.0;
                    [0, 1, 2].map(|c| one[c] + (other[c] - one[c]) * toward)
                }));
            }
        }
        assert!(!deepest.is_empty(), "{from:?}");
        for screen in [Primaries::Bt709, Primaries::DisplayP3, Primaries::Bt2020] {
            let squeeze = GamutSqueeze::new(from, screen).unwrap();
            for (light, paler, level) in deepest.iter().flat_map(|&light| {
                (0..=12).flat_map(move |paler| (0..=60).map(move |level| (light, paler, level)))
            }) {
                // From next to none of white in it to a tenth, and from 30
                // to 4,000 nits of its brightest channel.
                let white = 10.0f32.powf(-1.0 - paler as f32 / 2.0);
                let light = light.map(|c| c + white);
                let brightest = light[0].max(light[1]).max(light[2]);
                let nits = 30.0 * (4000.0f32 / 30.0).powf(level as f32 / 60.0);
                let light = light.map(|c| c / brightest * nits / GRADED_WHITE_NITS);
                let rgb = in_bt709(from, light);
                if by_rows(BT709_TO_LMS, rgb).iter().any(|&c| c < 0.0) {
                    continue;
                }
                let squeezed = squeeze.squeezed(rgb, GRADED_WHITE_NITS);
                let dimmest = dimmest_share(by_rows(squeeze.to_screen, squeezed));
                assert!(
                    dimmest > -0.01,
                    "{light:?} of {from:?} into {screen:?}: {dimmest}"
                );
            }
        }
    }
}

#[test]
fn steps_beside_one_where_a_gamut_goes_on_squeeze_as_hard() {
    let last = INTENSITIES - 1;
    let step = |row: usize, column: usize| row * HUES + column;
    let table: Vec<[f32; 2]> = (0..INTENSITIES * HUES)
        .map(|at| [at as f32, if at == step(10, 21) { 3.0 } else { 1.0 }])
        .collect();
    // Where none goes on, as it is.
    let none = vec![false; table.len()];
    assert_eq!(hardened(&table, &none)[..], table[..]);
    for (row, column, rows, columns) in [
        (10, 20, 9..=11, [19, 20, 21]),
        // Round past the first and the last hue, and at the table's ends.
        (0, 0, 0..=1, [HUES - 1, 0, 1]),
        (last, HUES - 1, last - 1..=last, [HUES - 2, HUES - 1, 0]),
    ] {
        let mut table = table.clone();
        table[step(row, column)][1] = 2.0;
        let mut goes_on = none.clone();
        goes_on[step(row, column)] = true;
        for (at, (now, was)) in hardened(&table, &goes_on).iter().zip(&table).enumerate() {
            let beside = rows.contains(&(at / HUES)) && columns.contains(&(at % HUES));
            // A step that squeezes harder stays, and is no other's reason to.
            let hard = if beside { was[1].max(2.0) } else { was[1] };
            assert_eq!(*now, [was[0], hard], "{row}, {column} at {at}");
        }
    }
}

#[test]
fn a_displays_gamut_is_squeezed_by_its_own_most_chroma_alone() {
    for from in [0, 2, 3, 4, 5] {
        let theirs = gamut_of(numbered(from));
        let into = gamut_of(Gamut::of_screen(Primaries::Bt709));
        let squeeze = GamutSqueeze::new(numbered(from), Primaries::Bt709).unwrap();
        for (at, intensity, turn) in table_steps() {
            let [screens, hard] = squeeze.table()[at];
            let first = edge(&theirs, intensity, turn);
            let most = most_chroma(&theirs, intensity, turn, first);
            let their_own = 1.0 / (1.0 - SQUEEZE_FROM) - 1.0 / (most / screens - SQUEEZE_FROM);
            let fits = first <= FITS_WITHIN * screens
                && most <= FITS_WITHIN * most_chroma(&into, intensity, turn, screens);
            let expected = if screens > 0.0 && !fits {
                their_own
            } else {
                0.0
            };
            assert_eq!(hard, expected, "{from} at {at}");
        }
    }
}

#[test]
fn a_displays_gamut_has_its_most_chroma_where_it_ends() {
    // P3, BT.2020, BT.601's for PAL and DCI-P3. BT.709 and BT.601's for NTSC
    // end for a stretch just before their pure blue, too little to see.
    for from in [0, 2, 4, 5] {
        let theirs = gamut_of(numbered(from));
        for (at, intensity, turn) in table_steps() {
            let first = edge(&theirs, intensity, turn);
            let most = most_chroma(&theirs, intensity, turn, first);
            // To within what the halvings leave.
            assert!(most >= first && most - first < 1e-5, "{from} at {at}");
        }
    }
}

#[test]
fn a_cameras_gamut_that_goes_on_ends_at_its_most_chroma() {
    for from in 6..=8 {
        let theirs = gamut_of(numbered(from));
        let mut farther = 0;
        for (at, intensity, turn) in table_steps() {
            let first = edge(&theirs, intensity, turn);
            let most = most_chroma(&theirs, intensity, turn, first);
            assert!(most >= first, "{from} at {at}: {most} under {first}");
            if most == first {
                continue;
            }
            farther += 1;
            let signals = |chroma: f32| {
                by_rows(
                    ICTCP_TO_LMS,
                    [intensity, chroma * turn[0], chroma * turn[1]],
                )
            };
            let real = |chroma, by: f32| {
                (signals(chroma).iter()).all(|signal| (-by..=1.0 + by).contains(signal))
            };
            let inside = |chroma| {
                by_rows(theirs, lms_at(intensity, turn, chroma))
                    .iter()
                    .all(|&c| c >= 0.0)
            };
            assert!(real(most, 1e-5) && inside(most), "{from} at {at}: {most}");
            let past = most + 1e-3;
            assert!(!real(past, 0.0) || !inside(past), "{from} at {at}: {most}");
        }
        assert!(farther > 100, "{from}: {farther}");
    }
}

#[test]
fn a_gamuts_most_chroma_is_squeezed_to_the_screens_edge() {
    for (from, screen) in [
        (0, Primaries::Bt709),
        (2, Primaries::DisplayP3),
        (7, Primaries::DisplayP3),
        (8, Primaries::Bt2020),
    ] {
        let theirs = gamut_of(numbered(from));
        let squeeze = GamutSqueeze::new(numbered(from), screen).unwrap();
        for (at, intensity, turn) in table_steps() {
            let [screens, hard] = squeeze.table()[at];
            if screens <= 0.0 {
                continue;
            }
            let first = edge(&theirs, intensity, turn);
            let most = most_chroma(&theirs, intensity, turn, first);
            let past = (most / screens - SQUEEZE_FROM).max(0.0);
            let to = SQUEEZE_FROM + past / (1.0 + past * hard);
            assert!(to < 1.002, "{from} into {screen:?} at {at}: {to}");
        }
    }
}

#[test]
fn a_color_of_no_light_or_none_is_left_as_it_is() {
    let squeeze = GamutSqueeze::new(numbered(2), Primaries::Bt709).unwrap();
    assert_eq!(squeeze.squeezed([0.0; 3], GRADED_WHITE_NITS), [0.0; 3]);
    let nan = squeeze.squeezed([f32::NAN, 0.5, 0.5], GRADED_WHITE_NITS);
    assert!(nan.iter().all(|c| c.is_nan() || c.is_finite()));
    let quick =
        squeeze.squeezed_quickly([f32::NAN, 0.5, 0.5], GRADED_WHITE_NITS, 0.0, Tables::get());
    assert!(quick.iter().all(|c| c.is_nan() || c.is_finite()));
    let blacker = squeeze.squeezed([-1.0, -1.0, -1.0], GRADED_WHITE_NITS);
    assert_eq!(blacker, [-1.0; 3]);
}

#[test]
fn the_table_is_read_between_its_steps_round_past_the_last_hue() {
    let squeeze = GamutSqueeze::new(numbered(2), Primaries::Bt709).unwrap();
    let table = squeeze.table();
    assert_eq!(table.len(), INTENSITIES * HUES);
    let step = std::f32::consts::TAU / HUES as f32;
    let at = |row: usize, column: usize| table[row * HUES + column];
    let intensity = |row: usize| row as f32 / (INTENSITIES - 1) as f32;
    assert_eq!(squeeze.at(intensity(10), 3.0 * step), at(10, 3));
    // A turn round is the same hue.
    let round = squeeze.at(intensity(10), 3.0 * step - std::f32::consts::TAU);
    assert!((round[0] - at(10, 3)[0]).abs() < 1e-5);
    // Halfway past the last hue, toward the first.
    let between = squeeze.at(intensity(20), (HUES as f32 - 0.5) * step);
    let expected = (at(20, HUES - 1)[0] + at(20, 0)[0]) / 2.0;
    assert!((between[0] - expected).abs() < 1e-5, "{between:?}");
    // Outside the intensities, the nearest.
    assert_eq!(squeeze.at(-1.0, 0.0), at(0, 0));
    assert_eq!(squeeze.at(2.0, 0.0), at(INTENSITIES - 1, 0));
}

#[test]
fn the_screens_edge_dims_toward_black() {
    let squeeze = GamutSqueeze::new(numbered(2), Primaries::Bt709).unwrap();
    let edges: Vec<f32> = (0..INTENSITIES)
        .map(|row| squeeze.table()[row * HUES][0])
        .collect();
    assert!(edges[0] < 1e-3, "{edges:?}");
    assert!(edges[1] < edges[16], "{edges:?}");
}

#[test]
fn quickly_a_color_is_squeezed_as_it_is_worked_out() {
    let squeeze = GamutSqueeze::new(numbered(0), Primaries::Bt709).unwrap();
    let tables = Tables::get();
    let protected = squeeze.protected_under(GRADED_WHITE_NITS);
    assert!(protected > 0.0 && protected < 0.5, "{protected}");
    let mut squeezed = 0;
    for r in 0..=10 {
        for g in 0..=10 {
            for b in 0..=10 {
                let p3 = [r, g, b].map(|c| c as f32 / 10.0);
                let rgb = in_bt709(numbered(0), p3);
                let worked = squeeze.squeezed(rgb, GRADED_WHITE_NITS);
                let quick = squeeze.squeezed_quickly(rgb, GRADED_WHITE_NITS, protected, tables);
                for (quick, worked) in quick.iter().zip(worked) {
                    assert!(
                        (quick - worked).abs() < 2e-3,
                        "{p3:?}: {quick} for {worked}"
                    );
                }
                squeezed += usize::from(worked != rgb);
            }
        }
    }
    assert!(squeezed > 100, "{squeezed}");
}

#[test]
fn quickly_a_color_with_enough_in_its_dimmest_channel_is_left_alone() {
    let squeeze = GamutSqueeze::new(numbered(0), Primaries::Bt709).unwrap();
    let tables = Tables::get();
    // Whatever's protected, a color it covers is left, though it'd be
    // squeezed were it worked out.
    let rgb = in_bt709(numbered(0), [1.0, 0.0, 0.0]);
    assert_ne!(squeeze.squeezed(rgb, GRADED_WHITE_NITS), rgb);
    assert_eq!(
        squeeze.squeezed_quickly(rgb, GRADED_WHITE_NITS, f32::NEG_INFINITY, tables),
        rgb
    );
    assert_ne!(
        squeeze.squeezed_quickly(rgb, GRADED_WHITE_NITS, 0.0, tables),
        rgb
    );
}

#[test]
fn a_hue_is_worked_out_quickly_as_atan2_works_it_out() {
    for step in 0..=3600 {
        let angle = (step as f32 / 1800.0 - 1.0) * std::f32::consts::PI;
        for chroma in [1e-6, 0.01, 0.5] {
            let (cp, ct) = (angle.sin() * chroma, angle.cos() * chroma);
            let (quick, exact) = (hue_of(ct, cp), cp.atan2(ct));
            // ±π are one hue.
            let apart = (quick - exact).abs();
            let apart = apart.min(std::f32::consts::TAU - apart);
            assert!(apart < 1e-5, "{angle}: {quick} for {exact}");
        }
    }
    assert_eq!(hue_of(0.0, 0.0), 0.0);
    assert_eq!(hue_of(-0.1, 0.0), std::f32::consts::PI);
    // No hue, but one the table's read at all the same.
    for (ct, cp) in [
        (f32::NAN, 0.1),
        (0.1, f32::NAN),
        (f32::INFINITY, f32::INFINITY),
    ] {
        let hue = hue_of(ct, cp);
        assert!(hue.is_nan() || hue.abs() <= std::f32::consts::PI, "{hue}");
    }
}
