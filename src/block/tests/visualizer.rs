use gpui::{Bounds, Context, Rgba, TestAppContext, VisualizerShader, Window, div, point, px};

use super::*;

const COLORS: Colors = [Rgba {
    r: 1.,
    g: 0.,
    b: 0.,
    a: 1.,
}; 4];

/// A speaker at 0.3 in a block drawn half see-through.
struct Faded;

impl Render for Faded {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        div()
            .size_full()
            .opacity(0.5)
            .child(speaker(0.3, COLORS, &theme))
    }
}

/// It fills what it's in, its rings in the text's color, as see-through as
/// what it's in, and glows in the colors it's given.
#[gpui::test]
fn a_speaker_is_as_see_through_as_what_its_in(cx: &mut TestAppContext) {
    cx.update(ui::testing::set_up);
    let (_, cx) = cx.add_window_view(|_, _| Faded);
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let (painted, viewport, text) = cx.update(|window, cx| {
        let text = Theme::get(window, cx).text;
        (window.painted_visualizers(), window.viewport_size(), text)
    });
    assert_eq!(
        painted,
        [(
            Bounds::new(point(px(0.), px(0.)), viewport),
            VisualizerShader::Speaker {
                level: 0.3,
                colors: COLORS,
                fill: SPEAKER_FILL,
            },
            text.opacity(0.5)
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
