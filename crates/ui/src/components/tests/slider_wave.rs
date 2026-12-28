use std::ops::Range;
use std::time::{Duration, Instant};

use gpui::{Bounds, Hsla, Pixels, point, px, size};
use hegel::TestCase;
use hegel::generators as gs;

use super::{Bend, Layer, Track, Wave, ripple, smooth};
use crate::components::slider::Travel;
use crate::theme::controls::{SLIDER_NOTCH, WAVE_HEIGHT, WAVE_WIDTH};
use crate::theme::motion::TRACK_WAVE;

const TRACK: Hsla = Hsla {
    h: 0.,
    s: 0.,
    l: 1.,
    a: 0.2,
};
const FILL: Hsla = Hsla {
    h: 0.6,
    s: 1.,
    l: 0.5,
    a: 1.,
};
const GAP: Hsla = Hsla {
    h: 0.,
    s: 0.,
    l: 0.,
    a: 1.,
};
const BRIGHT: Hsla = Hsla {
    h: 0.,
    s: 0.,
    l: 1.,
    a: 0.35,
};

/// Over a slider 1010 px wide, whose knob goes along 1000 of them.
fn area() -> Bounds<Pixels> {
    Bounds::new(point(px(20.), px(30.)), size(px(1010.), px(16.)))
}

fn travel() -> Travel {
    Travel::within(area(), px(5.))
}

fn share(tc: &TestCase) -> f32 {
    tc.draw(gs::floats::<f32>().min_value(0.).max_value(1.))
}

/// Any wave at any time before it's over.
fn bend(tc: &TestCase) -> Bend {
    let started = Instant::now();
    let wave = Wave {
        from: share(tc),
        to: share(tc),
        started,
    };
    let gone = TRACK_WAVE.mul_f32(share(tc) * 0.99);
    wave.bend(started + gone).expect("not over")
}

#[test]
fn a_wave_bends_the_track_for_its_time_and_no_longer() {
    let started = Instant::now();
    let wave = Wave {
        from: 0.2,
        to: 0.8,
        started,
    };
    assert!(wave.bend(started + TRACK_WAVE / 2).is_some());
    let ms = Duration::from_millis(1);
    assert!(wave.bend(started + TRACK_WAVE - ms).is_some());
    assert_eq!(wave.bend(started + TRACK_WAVE), None);
}

#[test]
fn as_it_passes_the_track_is_as_far_up_as_it_gets() {
    let bend = Bend {
        left: 0.2,
        right: 0.8,
        middle: 0.5,
        height: 1.,
    };
    let middle = travel().x(0.5);
    assert_eq!(bend.up(middle, travel()), WAVE_HEIGHT);
    let half = WAVE_WIDTH / 2.;
    assert_eq!(bend.stretch(travel()), middle - half..middle + half);
    let lowest = (0..100_u8)
        .map(|step| bend.up(middle + half * (f32::from(step) / 100.), travel()))
        .fold(px(0.), Pixels::min);
    assert!(lowest < px(-1.), "and down beside it: {lowest:?}");
}

/// A wave goes one way, from one of its ends to the other, and starts and
/// ends flat.
#[hegel::test]
fn a_wave_goes_from_one_end_to_the_other(tc: TestCase) {
    let wave = Wave {
        from: share(&tc),
        to: share(&tc),
        started: Instant::now(),
    };
    let (sooner, later) = (share(&tc), share(&tc));
    let (sooner, later) = (sooner.min(later), sooner.max(later));
    let gone = |age: f32| (wave.middle(age) - wave.from).abs();
    let whole = (wave.to - wave.from).abs();
    assert!(gone(sooner) <= gone(later) + 1e-6);
    assert!(gone(later) <= whole + 1e-6);
    assert!((gone(1.) - whole).abs() < 1e-6);
    assert!((0. ..=1.).contains(&Wave::height(later)));
    assert_eq!((Wave::height(0.), Wave::height(1.)), (0., 0.));
}

/// The track doesn't tear: it's still at the ends of the stretch that
/// bends, which stays between the ends of the wave, and it's never far from
/// where it is a pixel on.
#[hegel::test]
fn a_track_bends_only_a_little_and_in_one_piece(tc: TestCase) {
    let bend = bend(&tc);
    let Range { start, end } = bend.stretch(travel());
    assert!(start <= end);
    let slack = px(1e-2);
    assert!(start >= travel().x(bend.left) - slack && end <= travel().x(bend.right) + slack);
    for edge in [start, end] {
        let up = bend.up(edge, travel());
        assert!(up.abs() < px(0.01), "still at {edge:?}: {up:?}");
    }
    let x = start + (end - start) * share(&tc);
    let up = bend.up(x, travel());
    assert!(up.abs() <= WAVE_HEIGHT);
    let next = bend.up(x + px(1.), travel());
    assert!((next - up).abs() < px(1.), "{up:?} to {next:?}");
}

#[test]
fn a_ripple_is_highest_in_the_middle_and_flat_at_its_edges() {
    assert_eq!(ripple(0.), 1.);
    for edge in [-1., 1., -5., 5.] {
        assert!(ripple(edge).abs() < 1e-6, "{edge}");
    }
    for step in 1_u8..=100 {
        let off = f32::from(step) / 100.;
        assert!(ripple(off).abs() < 1., "{off}");
        assert!(
            (ripple(off) - ripple(-off)).abs() < 1e-6,
            "the same both ways"
        );
    }
    assert_eq!((smooth(-1.), smooth(0.5), smooth(2.)), (0., 0.5, 1.));
}

/// Each part of a bent track is where the elements have it at rest.
#[test]
fn a_track_has_its_layers_in_order() {
    let track = Track {
        track: TRACK,
        loaded: Some(0.5..2.),
        value: (0.5, FILL),
        zero: None,
        notches: (vec![0.25], GAP),
        part: Some((0.2..0.8, BRIGHT)),
    };
    let layer = |along: Range<f32>, color: Hsla, round: bool| Layer {
        along: px(along.start)..px(along.end),
        color,
        round,
    };
    let notch = f32::from(SLIDER_NOTCH) / 2.;
    assert_eq!(
        track.layers(area(), travel()),
        [
            layer(20. ..1030., TRACK, true),
            layer(525. ..1030., TRACK, true),
            layer(225. ..525., FILL, false),
            layer(275. - notch..275. + notch, GAP, false),
            layer(225. ..825., BRIGHT, false),
        ]
    );
    // With no part, it's filled from its left end.
    let mut whole = Track {
        part: None,
        ..track
    };
    let layers = whole.layers(area(), travel());
    assert_eq!(layers[2], layer(20. ..525., FILL, true));
    // From its zero, to either side.
    for (zero, along) in [(0.75, 0.5..0.75), (0.25, 0.25..0.5)] {
        whole.zero = Some(zero);
        let x = |share: f32| travel().x(share);
        let filled = &whole.layers(area(), travel())[2];
        assert_eq!(filled.along, x(along.start)..x(along.end));
        assert!(!filled.round);
    }
    // What it doesn't have isn't drawn.
    let empty = Track {
        track: TRACK,
        loaded: None,
        value: (0., FILL),
        zero: None,
        notches: (Vec::new(), GAP),
        part: None,
    };
    assert_eq!(empty.layers(area(), travel()).len(), 1);
}

/// Wherever the knob is, a bent track with a part has no fill left of it,
/// and none right of the knob.
#[hegel::test]
fn a_track_with_a_part_is_filled_only_from_its_start(tc: TestCase) {
    let (start, end, value) = (share(&tc), share(&tc), share(&tc));
    let part = start.min(end)..start.max(end);
    let track = Track {
        track: TRACK,
        loaded: None,
        value: (value, FILL),
        zero: None,
        notches: (Vec::new(), GAP),
        part: Some((part.clone(), BRIGHT)),
    };
    let layers = track.layers(area(), travel());
    let mut fills = layers.iter().filter(|layer| layer.color == FILL);
    let filled = fills.next().map(|layer| layer.along.clone());
    assert!(fills.next().is_none());
    let (from, to) = (travel().x(part.start), travel().x(value));
    assert_eq!(filled, (from < to).then_some(from..to));
}
