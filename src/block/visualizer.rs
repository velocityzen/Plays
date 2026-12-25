//! What plays behind a sound file's cover and lines: a visualizer, drawn by
//! a shader of its own, fed what's playing.

use gpui::prelude::*;
use gpui::{Div, Hsla, Pixels, VisualizerShader, canvas, div, relative};
use media::player::Player;
use media::spectrum::{BANDS, Spectrum};

use super::cover_colors::Colors;

use ui::theme::Theme;
use ui::theme::motion::{ECHO_FALLOFF, ECHO_RISE, LEVEL_FALLOFF, WAVE_RISE};
use ui::theme::player::{
    SPEAKER_FILL, WAVE_ECHO_OPACITY, WAVE_FILL, WAVE_HEADROOM, WAVE_HEIGHT, WAVE_MAX_HEIGHT,
};

/// A speaker filling what it's in: two thin rings, blurred a little, its rim
/// and its cone's edge, which move out with `level`, from 0 to 1, and glow
/// in `colors`.
pub(super) fn speaker(level: f32, colors: Colors, theme: &Theme) -> impl IntoElement {
    let shader = VisualizerShader::Speaker {
        level,
        colors,
        fill: SPEAKER_FILL,
    };
    visualizer(shader, theme.text).inset_0()
}

/// `shader` filling what it's in, in `color`, to be put somewhere.
fn visualizer(shader: VisualizerShader, color: Hsla) -> impl Styled + IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| window.paint_visualizer(bounds, shader, color),
    )
    .absolute()
}

/// The wave across the bottom of a sound file's block: a line as high in
/// each place as a band of the sound is loud, the lowest pitches at the
/// left; and an echo of it behind, slower to rise and to fall.
#[derive(Default)]
pub(super) struct Wave {
    /// Made as it first shows.
    spectrum: Option<Box<Spectrum>>,
    line: [f32; BANDS],
    echo: [f32; BANDS],
}

impl Wave {
    /// Move toward what `player` plays now, for this frame.
    pub(super) fn follow(&mut self, player: &Player) {
        let bands = player.bands(self.spectrum.get_or_insert_default());
        self.move_to(&bands);
    }

    /// Move toward `bands` for a frame, faster up than down.
    pub(super) fn move_to(&mut self, bands: &[f32; BANDS]) {
        for (at, &band) in bands.iter().enumerate() {
            step(&mut self.line[at], band, WAVE_RISE, LEVEL_FALLOFF);
            step(&mut self.echo[at], band, ECHO_RISE, ECHO_FALLOFF);
        }
    }

    /// It's yet to come to rest.
    pub(super) fn moves(&self) -> bool {
        self.line.iter().chain(&self.echo).any(|&at| at > 0.005)
    }

    /// Its line and its echo, in `colors`, and the room they move in: as
    /// wide as what it's in, `beside` out at its sides too, and `below`
    /// above the bottom, where their glow falls to.
    pub(super) fn render(
        &self,
        colors: Colors,
        below: Pixels,
        beside: Pixels,
        theme: &Theme,
    ) -> Div {
        let line = |heights, fill, color| {
            let shader = VisualizerShader::Wave {
                heights,
                rest: below,
                headroom: WAVE_HEADROOM,
                colors,
                fill,
            };
            visualizer(shader, color)
                .left(-beside)
                .right(-beside)
                .top(-WAVE_HEADROOM)
                .bottom(-below)
        };
        div()
            .relative()
            .w_full()
            .h(relative(WAVE_HEIGHT))
            .max_h(WAVE_MAX_HEIGHT)
            .child(line(self.echo, 0., theme.text.opacity(WAVE_ECHO_OPACITY)))
            .child(line(self.line, WAVE_FILL, theme.text))
    }
}

/// Move `at` a frame toward `to`: by `rise` of the way up, or down, keeping
/// `falloff` of how far above it is.
fn step(at: &mut f32, to: f32, rise: f32, falloff: f32) {
    let kept = if to > *at { 1. - rise } else { falloff };
    *at = to + (*at - to) * kept;
}

#[cfg(test)]
#[path = "tests/visualizer.rs"]
mod tests;
