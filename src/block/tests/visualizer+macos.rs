use gpui::{
    Bounds, DevicePixels, Hsla, Rgba, VisualizerShader, black, point, px, rgb, size, white,
};

/// The most the speaker's rim's radius is, in a block whose shorter
/// side is 200 px.
const RADIUS: f32 = 0.46 * 200.;

/// A speaker in `color` at `level`, over black, in a block `width` by 200
/// px: how bright each pixel is, row by row.
struct Speaker {
    width: i32,
    pixels: Vec<[f32; 4]>,
}

impl Speaker {
    fn draw(width: i32, level: f32, color: Hsla) -> Self {
        let block = Bounds::new(point(px(0.), px(0.)), size(px(width as f32), px(200.)));
        let pixels = gpui::render_offscreen(
            size(DevicePixels(width), DevicePixels(200)),
            &[(block, black().into())],
            &[(block, VisualizerShader::Speaker { level }, color)],
            &[],
        );
        Self { width, pixels }
    }

    /// How bright the pixel at `x`, `y` in the block is.
    fn at(&self, x: usize, y: usize) -> f32 {
        self.pixels[y * self.width as usize + x][0]
    }

    /// How bright the pixels right of its middle are, from `from` to `to`
    /// radii out, or up from it: how many pixels' worth of light there.
    fn right(&self, from: f32, to: f32) -> f32 {
        let middle = self.width as usize / 2;
        Self::out(from, to).map(|x| self.at(middle + x, 100)).sum()
    }

    fn up(&self, from: f32, to: f32) -> f32 {
        let middle = self.width as usize / 2;
        Self::out(from, to).map(|y| self.at(middle, 99 - y)).sum()
    }

    /// The pixels from `from` to `to` radii out.
    fn out(from: f32, to: f32) -> std::ops::RangeInclusive<usize> {
        (from * RADIUS) as usize..=(to * RADIUS) as usize
    }

    /// How far right of its middle the light between `from` and `to`
    /// radii is, on the whole, in radii, and how far it spreads from
    /// there, in pixels (its standard deviation).
    fn middle_of(&self, from: f32, to: f32) -> (f32, f32) {
        let middle = self.width as usize / 2;
        let light: Vec<(f32, f32)> = Self::out(from, to)
            .map(|x| (x as f32 + 0.5, self.at(middle + x, 100)))
            .collect();
        let total: f32 = light.iter().map(|(_, shade)| shade).sum();
        let mean = light.iter().map(|(x, shade)| x * shade).sum::<f32>() / total;
        let spread = light
            .iter()
            .map(|(x, shade)| (x - mean).powi(2) * shade)
            .sum::<f32>()
            / total;
        (mean / RADIUS, spread.sqrt())
    }
}

/// Two rings in the middle of its block, as wide as its shorter side
/// lets them be, as wide across as up: its rim, a pixel's worth of
/// light, and in it its cone's edge, two pixels' worth; and nothing
/// else.
#[test]
fn a_speaker_is_two_thin_rings_in_the_middle_of_its_block() {
    for width in [200, 320] {
        let speaker = Speaker::draw(width, 0., white());
        for (from, to, light, what) in [
            (0.95, 1.0, 1., "the rim"),
            (0.8, 0.88, 2., "the cone's edge"),
            (0., 0.8, 0., "inside"),
            (0.88, 0.94, 0., "between them"),
            (1.0, 1.08, 0., "outside"),
        ] {
            let (across, up) = (speaker.right(from, to), speaker.up(from, to));
            assert!(
                (across - light).abs() < 0.05,
                "{what} across {width}: {across}"
            );
            assert!((up - light).abs() < 0.05, "{what} up {width}: {up}");
        }
        assert!(speaker.at(2, 2) < 0.01, "a corner of {width}");
    }
}

/// Its rings are blurred a little: their light spreads further than
/// a sharp line's would, half a pixel either side of a pixel wide one.
#[test]
fn a_speakers_rings_are_soft() {
    let speaker = Speaker::draw(200, 0., white());
    let (_, rim) = speaker.middle_of(0.95, 1.06);
    let (_, cone) = speaker.middle_of(0.78, 0.94);
    assert!(rim > 0.45, "the rim spreads {rim} px");
    assert!(cone > 0.68, "the cone's edge spreads {cone} px");
}

/// With the level, both rings move out, the cone's edge twice as far as
/// the rim, each as wide as it was.
#[test]
fn a_speakers_rings_move_out_with_the_level() {
    for (level, rim, cone) in [(0., 0.96, 0.84), (0.5, 0.98, 0.88), (1., 1., 0.92)] {
        let speaker = Speaker::draw(200, level, white());
        let (at, _) = speaker.middle_of(0.95, 1.06);
        assert!((at - rim).abs() < 0.01, "the rim at {level}: {at}");
        let (at, _) = speaker.middle_of(0.78, 0.94);
        assert!((at - cone).abs() < 0.01, "the cone's edge at {level}: {at}");
        let light = speaker.right(0.95, 1.06);
        assert!(
            (light - 1.).abs() < 0.05,
            "the rim's light at {level}: {light}"
        );
        let light = speaker.right(0.78, 0.94);
        assert!(
            (light - 2.).abs() < 0.05,
            "the cone's light at {level}: {light}"
        );
    }
    assert_eq!(
        Speaker::draw(200, 2., white()).pixels,
        Speaker::draw(200, 1., white()).pixels
    );
}

/// A few pixels across, where its rings meet, no brighter than its
/// color: their light doesn't add up.
#[test]
fn a_small_speakers_rings_dont_add_up_where_they_meet() {
    let block = Bounds::new(point(px(0.), px(0.)), size(px(20.), px(20.)));
    let pixels = gpui::render_offscreen(
        size(DevicePixels(20), DevicePixels(20)),
        &[(block, black().into())],
        &[(
            block,
            VisualizerShader::Speaker { level: 0. },
            white().opacity(0.5),
        )],
        &[],
    );
    let brightest = pixels.iter().map(|[r, ..]| *r).fold(0., f32::max);
    assert!(brightest > 0.4 && brightest < 0.51, "{brightest}");
}

/// Drawn in its color, as see-through as it is.
#[test]
fn a_speaker_is_drawn_in_its_color() {
    let speaker = Speaker::draw(200, 0., white().opacity(0.5));
    let rim = speaker.right(0.95, 1.0);
    assert!((rim - 0.5).abs() < 0.03, "{rim}");
    let red = Speaker::draw(200, 0., gpui::red());
    let [r, g, b, _] = red.pixels[100 * 200 + 100 + (0.96 * RADIUS) as usize];
    assert!(r > 0.4 && g < 0.05 && b < 0.05, "{r} {g} {b}");
}

/// A wave 320 by 200 px, over black, in white, its line resting 50 px above
/// the bottom and 30 below the top at its highest.
struct Wave {
    heights: [f32; 32],
    colors: [Rgba; 4],
    fill: f32,
}

impl Default for Wave {
    fn default() -> Self {
        Self {
            heights: [0.; 32],
            colors: [rgb(0x808080); 4],
            fill: 0.,
        }
    }
}

impl Wave {
    /// Each pixel, row by row.
    fn draw(self) -> Vec<[f32; 4]> {
        let block = Bounds::new(point(px(0.), px(0.)), size(px(320.), px(200.)));
        let shader = VisualizerShader::Wave {
            heights: self.heights,
            rest: px(50.),
            headroom: px(30.),
            colors: self.colors,
            fill: self.fill,
        };
        gpui::render_offscreen(
            size(DevicePixels(320), DevicePixels(200)),
            &[(block, black().into())],
            &[(block, shader, white())],
            &[],
        )
    }
}

/// The brightest row of the column at `x`: where the line is.
fn line_at(pixels: &[[f32; 4]], x: usize) -> usize {
    let bright = |y: &usize| pixels[y * 320 + x][0];
    (0..200)
        .max_by(|one, other| bright(one).total_cmp(&bright(other)))
        .unwrap()
}

/// At rest it's level, as far above the bottom as it's told, from edge to
/// edge; at its highest, as far below the top; and between, by height.
#[test]
fn a_waves_line_is_as_high_as_it_is_told() {
    for (height, row) in [(0., 150), (0.5, 90), (1., 30), (7., 30), (-7., 150)] {
        let pixels = Wave {
            heights: [height; 32],
            ..Wave::default()
        }
        .draw();
        for x in [0, 100, 160, 319] {
            let line = line_at(&pixels, x);
            assert!(
                line.abs_diff(row) <= 1,
                "{height} at {x}: {line}, not {row}"
            );
        }
    }
    // Up in one place, it comes down to both sides, with no corner.
    let mut heights = [0.; 32];
    heights[15..=16].fill(1.);
    let pixels = Wave {
        heights,
        ..Wave::default()
    }
    .draw();
    let [left, top, right] = [40, 160, 280].map(|x| line_at(&pixels, x));
    assert!(
        top < 70 && left > 145 && right > 145,
        "{left} {top} {right}"
    );
}

/// Its glow is in its colors, from the left to the right edge, fades away
/// from the line, and is gone at the top, however high the line is.
#[test]
fn a_waves_glow_is_in_its_colors_and_gone_at_the_top() {
    let colors = [rgb(0xff0000), rgb(0x00ff00), rgb(0x00ff00), rgb(0x0000ff)];
    let pixels = Wave {
        heights: [1.; 32],
        colors,
        fill: 0.,
    }
    .draw();
    let at = |x: usize, y: usize| pixels[y * 320 + x];
    let [r, g, b, _] = at(2, 38);
    assert!(r > 0.1 && r > 5. * g && r > 5. * b, "left: {r} {g} {b}");
    let [r, g, b, _] = at(160, 38);
    assert!(g > 0.1 && g > 5. * r && g > 5. * b, "middle: {r} {g} {b}");
    let [r, g, b, _] = at(317, 38);
    assert!(b > 0.1 && b > 5. * r && b > 5. * g, "right: {r} {g} {b}");
    assert!(at(160, 40)[1] > at(160, 60)[1] && at(160, 60)[1] > at(160, 120)[1]);
    for x in [2, 160, 317] {
        assert!(
            at(x, 0)[..3].iter().all(|&channel| channel < 0.02),
            "{:?}",
            at(x, 0)
        );
    }
}

/// Filled, there's light under its line, less toward the bottom, where
/// it's gone, and no more above it.
#[test]
fn a_waves_fill_is_under_its_line() {
    let [none, some] = [0., 0.5].map(|fill| {
        Wave {
            fill,
            ..Wave::default()
        }
        .draw()
    });
    let more = |y: usize| some[y * 320 + 160][0] - none[y * 320 + 160][0];
    assert!(more(140).abs() < 0.01, "above");
    assert!(
        more(160) > more(180) && more(180) > 0.02,
        "{} {}",
        more(160),
        more(180)
    );
    assert!(more(199) < 0.02, "at the bottom: {}", more(199));
}
