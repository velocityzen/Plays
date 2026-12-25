use gpui::{Bounds, Context, TestAppContext, VisualizerShader, Window, div, point, px, red};

use super::*;

/// A speaker at 0.3 in a block drawn half see-through.
struct Faded;

impl Render for Faded {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .opacity(0.5)
            .child(speaker(0.3, red().opacity(0.8)))
    }
}

/// It fills what it's in, in its color, as see-through as that and what
/// it's in together.
#[gpui::test]
fn a_speaker_is_as_see_through_as_what_its_in(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Faded);
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let (painted, viewport) =
        cx.update(|window, _| (window.painted_visualizers(), window.viewport_size()));
    assert_eq!(
        painted,
        [(
            Bounds::new(point(px(0.), px(0.)), viewport),
            VisualizerShader::Speaker { level: 0.3 },
            red().opacity(0.4)
        )]
    );
}

/// The bands of a sound with one loud pitch, at `at`.
fn one_loud(at: usize) -> [f32; BANDS] {
    std::array::from_fn(|band| if band == at { 1. } else { 0. })
}

/// Each place of a wave goes up toward how loud its band is, its echo
/// after it, and comes down slower than it went up, the echo last.
#[test]
fn a_wave_rises_with_its_bands_and_its_echo_follows() {
    let mut wave = Wave::default();
    assert!(!wave.moves(), "at rest");
    let loud = one_loud(7);
    let mut line = 0.;
    for _ in 0..5 {
        wave.move_to(&loud);
        assert!(wave.line[7] > line && wave.line[7] < 1.);
        assert!(wave.echo[7] > 0. && wave.echo[7] < wave.line[7]);
        line = wave.line[7];
    }
    assert!(wave.moves());
    assert_eq!((wave.line[6], wave.line[8]), (0., 0.), "the others rest");

    // Silent, both come down, never past the bottom, to rest in the end.
    let risen = wave.line[7];
    wave.move_to(&[0.; BANDS]);
    assert!(risen - wave.line[7] < risen / 2., "slower than up");
    for _ in 0..40 {
        wave.move_to(&[0.; BANDS]);
        assert!(wave.line[7] >= 0.);
    }
    assert!(wave.echo[7] > wave.line[7], "the echo is still up");
    for _ in 0..200 {
        wave.move_to(&[0.; BANDS]);
    }
    assert!(!wave.moves());
}

/// The speaker and the wave, drawn off screen by the renderer windows use on macOS
/// (Linux's has the same shader in WGSL), at a point a pixel.
#[cfg(target_os = "macos")]
#[path = "visualizer+macos.rs"]
mod drawn;
