//! A sound file's block: its cover, sized to the block, and under it its
//! title, who made it, its album and its quality.

use gpui::{
    Bounds, Hsla, Pixels, Rgba, TestAppContext, VisualTestContext, VisualizerShader, px, size,
};

use super::{drawn_in, open};
use crate::settings::{ControlsVisibility, Save, Settings, ThemeMode, Visualizer};
use crate::testing::view_of;
use crate::testing::{self, find, fixture, shows, wait_until};
use media::spectrum::BANDS;
use ui::theme::Theme;
use ui::theme::motion::COVER_TURN;
use ui::theme::panel;
use ui::theme::player::{COVER_MIN_SIZE, NO_COVER_ICON_SCALE, NO_COVER_SCALE};

#[gpui::test]
fn a_tagged_song_shows_its_title_artist_album_and_quality(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["tune.flac"], false);
    for (selector, line) in [
        ("sound-title", "Tone"),
        ("sound-artist", "Plays"),
        ("sound-album", "Fixtures — Various Artists"),
        ("sound-quality", "FLAC · 24-bit · 96 kHz · Mono · 489 kb/s"),
    ] {
        assert_eq!(drawn_in(&mut cx, selector), [line], "{selector}");
    }
}

#[gpui::test]
fn a_sound_with_no_tags_is_titled_by_its_file(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["tone.m4a"], false);
    assert_eq!(drawn_in(&mut cx, "sound-title"), ["tone.m4a"]);
    assert!(!shows(&mut cx, "sound-artist"));
    assert!(!shows(&mut cx, "sound-album"));
    assert_eq!(
        drawn_in(&mut cx, "sound-quality"),
        ["AAC LC · 48 kHz · Mono · 32 kb/s"]
    );
}

/// The block's padding at its sides.
const SIDES: Pixels = px(16.);

/// The block's bounds, and its cover's, in a window `width` by `height`.
fn cover_in(
    cx: &mut VisualTestContext,
    width: f32,
    height: f32,
) -> (Bounds<Pixels>, Bounds<Pixels>) {
    cx.simulate_resize(size(px(width), px(height)));
    (find(cx, "block-0"), find(cx, "sound-cover"))
}

/// Its cover is square and as large as fits with the rest under it,
/// between where the header and the controls go: as wide as the block
/// lets it be in a tall block, as tall as the rest leaves in a wide one,
/// and never less than its least size. It grows as the window does.
fn cover_fits_its_block(cx: &mut VisualTestContext) {
    let square = |cover: Bounds<Pixels>| (cover.size.width - cover.size.height).abs() < px(0.5);

    let (block, cover) = cover_in(cx, 900., 400.);
    assert!(square(cover), "{cover:?}");
    assert!(
        (cover.top() - block.top() - panel::TOP).abs() < px(0.5),
        "as tall as fits below the header in {block:?}: {cover:?}"
    );
    assert!(cover.size.width < block.size.width - SIDES * 2.);
    let (title, quality) = (find(cx, "sound-title"), find(cx, "sound-quality"));
    assert!(title.top() > cover.bottom(), "the rest under it: {title:?}");
    let seek = find(cx, "seek");
    assert!(
        quality.bottom() < seek.top(),
        "above the controls: {quality:?}, {seek:?}"
    );

    let (block, cover) = cover_in(cx, 300., 800.);
    assert!(square(cover), "{cover:?}");
    assert!(
        (cover.left() - block.left() - SIDES).abs() < px(0.5)
            && (block.right() - cover.right() - SIDES).abs() < px(0.5),
        "as wide as {block:?} lets it be: {cover:?}"
    );
    assert!(cover.top() > block.top() + panel::TOP + px(1.));

    let (block, cover) = cover_in(cx, 180., 160.);
    assert_eq!(cover.size, size(COVER_MIN_SIZE, COVER_MIN_SIZE));
    let quality = find(cx, "sound-quality");
    assert!(
        quality.left() >= block.left() + SIDES && quality.right() <= block.right() - SIDES,
        "the quality in {block:?}: {quality:?}"
    );

    let mut before = px(0.);
    for step in 0..12 {
        let grown = step as f32 * 60.;
        let (_, cover) = cover_in(cx, 240. + grown, 200. + grown);
        assert!(square(cover), "{cover:?}");
        assert!(
            cover.size.width >= before,
            "{cover:?} smaller than {before:?}"
        );
        before = cover.size.width;
    }
    assert!(before > px(400.), "{before:?}");
}

#[gpui::test]
fn a_sounds_cover_is_as_large_as_fits_its_block(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let path = testing::sound_with_a_cover("sound-cover");
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![path], cx)
        })
        .unwrap();
    wait_until(&mut cx, |cx| {
        window
            .read_with(cx, |player_window, cx| {
                player_window
                    .blocks()
                    .first()
                    .is_some_and(|block| block.read(cx).player().cover().is_some())
            })
            .unwrap()
    });
    cover_fits_its_block(&mut cx);
    assert_eq!(
        find(&mut cx, "sound-cover-art"),
        find(&mut cx, "sound-cover")
    );
    assert!(!shows(&mut cx, "sound-no-cover"));
}

/// The circle standing in for a missing cover grows and shrinks as a
/// cover would, in the middle of its room, and its icon with it, in the
/// middle of the circle.
#[gpui::test]
fn a_sound_with_no_cover_has_a_circle_as_large_as_fits_its_block(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["tone.m4a"], false);
    // Once it has looked for one.
    wait_until(&mut cx, |cx| {
        window
            .read_with(cx, |player_window, cx| {
                player_window.blocks()[0].read(cx).player().cover_known()
            })
            .unwrap()
    });
    cover_fits_its_block(&mut cx);
    for (width, height) in [(900., 400.), (300., 800.)] {
        let (_, room) = cover_in(&mut cx, width, height);
        let circle = find(&mut cx, "sound-no-cover");
        assert!(
            (circle.size.width - room.size.width * NO_COVER_SCALE).abs() < px(0.5)
                && (circle.size.height - circle.size.width).abs() < px(0.5),
            "{circle:?} in {room:?}"
        );
        assert!((circle.center() - room.center()).x.abs() < px(0.5));
        assert!((circle.center() - room.center()).y.abs() < px(0.5));
        // Within a pixel, as its edges are put on whole ones.
        let icon = find(&mut cx, "sound-no-cover-icon");
        assert!(
            (icon.size.width - circle.size.width * NO_COVER_ICON_SCALE).abs() < px(1.)
                && (icon.size.height - icon.size.width).abs() < px(1.),
            "{icon:?} in {circle:?}"
        );
        assert!((icon.center() - circle.center()).x.abs() < px(1.));
        assert!((icon.center() - circle.center()).y.abs() < px(1.));
    }
    assert!(!shows(&mut cx, "sound-cover-art"));
}

/// A sound plays over a speaker filling its block, in the text's color,
/// whose cone moves with its level; a video over none.
#[gpui::test]
fn a_sound_plays_over_a_speaker_moving_with_its_level(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["tone.m4a"], true);
    let block = window
        .read_with(&cx, |player_window, _| player_window.blocks()[0].clone())
        .unwrap();
    let view = view_of(window, &block, &cx);
    view.update(&mut cx, |view, cx| {
        view.set_level(0.8);
        cx.notify();
    });
    let bounds = find(&mut cx, "block-0");
    let (level, color) =
        cx.update(|window, cx| (view.read(cx).level(), Theme::get(window, cx).text));
    assert!(level > 0.1, "{level}");
    let painted = cx.update(|window, _| window.painted_visualizers());
    let [(at, VisualizerShader::Speaker { level: moved, .. }, painted_in)] = painted[..] else {
        panic!("{painted:?}");
    };
    assert_eq!((at, moved, painted_in), (bounds, level, color));

    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx)
        })
        .unwrap();
    wait_until(&mut cx, |cx| {
        window
            .read_with(cx, |player_window, cx| {
                player_window.blocks().len() == 2
                    && player_window.blocks()[1].read(cx).player().is_known()
            })
            .unwrap()
    });
    find(&mut cx, "block-1");
    let painted = cx.update(|window, _| window.painted_visualizers());
    assert_eq!(painted.len(), 1, "for the sound alone: {painted:?}");
}

/// The colors a sound's visualizer glows in now.
fn glow(cx: &mut VisualTestContext) -> [Rgba; 4] {
    find(cx, "block-0");
    let painted = cx.update(|window, _| window.painted_visualizers());
    match painted[0].1 {
        VisualizerShader::Speaker { colors, .. } | VisualizerShader::Wave { colors, .. } => colors,
    }
}

/// How far from gray the most colorful of `colors` is.
fn most_colorful(colors: [Rgba; 4]) -> f32 {
    let saturation = |color| Hsla::from(color).s;
    colors.map(saturation).into_iter().fold(0., f32::max)
}

/// The speaker glows in its cover's colors, as the wave does, darker in
/// light mode, to stand out in both.
#[gpui::test]
fn a_sounds_visualizers_glow_in_its_covers_colors(cx: &mut TestAppContext) {
    let (_, mut cx, _) = testing::playing_with_a_cover(cx, "cover-glow");
    let mut glows = |theme, visualizer| {
        cx.update(|_, cx| {
            Settings::update(cx, Save::Later, |s| {
                s.theme = theme;
                s.music_mode.visualizer = visualizer;
            })
        });
        glow(&mut cx)
    };
    let dark = glows(ThemeMode::Dark, Visualizer::Speaker);
    let light = glows(ThemeMode::Light, Visualizer::Speaker);
    assert_eq!(dark, glows(ThemeMode::Dark, Visualizer::Wave));
    assert_eq!(light, glows(ThemeMode::Light, Visualizer::Wave));
    for (dark, light) in dark.into_iter().zip(light) {
        assert!(most_colorful([dark; 4]) > 0.4 && most_colorful([light; 4]) > 0.4);
        assert!(
            Hsla::from(dark).l > Hsla::from(light).l,
            "{dark:?} {light:?}"
        );
    }
}

/// Going on to a file with another cover, it fades from the colors of the
/// one before to the next's, a little more each frame, and stays in them.
#[gpui::test]
fn a_sounds_visualizers_fade_to_the_next_covers_colors(cx: &mut TestAppContext) {
    let far = |one: [Rgba; 4], other: [Rgba; 4]| -> f32 {
        let apart = |(one, other): (Rgba, Rgba)| {
            (one.r - other.r).abs() + (one.g - other.g).abs() + (one.b - other.b).abs()
        };
        one.into_iter().zip(other).map(apart).sum()
    };
    let (_, mut cx, block) = testing::playing_with_a_cover(cx, "cover-colors-1");
    let greens = [[30, 200, 40], [20, 160, 60]];
    let next = testing::sound_with_a_cover_of("cover-colors-2", greens);
    let from = glow(&mut cx);
    block.update(&mut cx, |block, cx| block.play_instead(next, cx));
    wait_until(&mut cx, |cx| {
        block.read_with(cx, |block, _| block.player().cover_known())
    });
    let mut before = glow(&mut cx);
    assert!(far(from, before) < 0.01, "{from:?} {before:?}");
    let mut gone = 0.;
    for _ in 0..10 {
        testing::step_clock(&mut cx, COVER_TURN / 10);
        let now = glow(&mut cx);
        let step = far(before, now);
        assert!(step > 0. && far(from, now) > gone, "{before:?} {now:?}");
        (before, gone) = (now, far(from, now));
    }
    for color in before {
        assert!(color.g > color.r && color.g > color.b, "{color:?}");
    }
    testing::step_clock(&mut cx, COVER_TURN);
    assert_eq!(glow(&mut cx), before, "there");
}

/// A visualizer picked once the next cover shows glows in its colors at
/// once, not in those of a cover long gone.
#[gpui::test]
fn a_visualizer_turned_on_glows_at_once_in_the_colors_of_the_cover_that_shows(
    cx: &mut TestAppContext,
) {
    let (_, mut cx, block) = testing::playing_with_a_cover(cx, "cover-colors-off-1");
    let pick = |visualizer, cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            Settings::update(cx, Save::Later, |s| s.music_mode.visualizer = visualizer)
        });
    };
    let [first, ..] = glow(&mut cx);
    assert!(first.g < first.r.max(first.b), "{first:?}");
    pick(Visualizer::None, &mut cx);
    assert_eq!(visualizers(&mut cx), 0);
    let greens = [[30, 200, 40], [20, 160, 60]];
    let next = testing::sound_with_a_cover_of("cover-colors-off-2", greens);
    block.update(&mut cx, |block, cx| block.play_instead(next, cx));
    wait_until(&mut cx, |cx| {
        block.read_with(cx, |block, _| block.player().cover_known())
    });
    pick(Visualizer::Speaker, &mut cx);
    let glows = glow(&mut cx);
    for color in glows {
        assert!(color.g > color.r && color.g > color.b, "{color:?}");
    }
    testing::step_clock(&mut cx, COVER_TURN);
    assert_eq!(glow(&mut cx), glows, "and stays in them");
}

/// With no cover, it glows in gray.
#[gpui::test]
fn a_sounds_speaker_with_no_cover_glows_in_gray(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["tone.m4a"], false);
    for theme in [ThemeMode::Dark, ThemeMode::Light] {
        cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.theme = theme));
        let colors = glow(&mut cx);
        assert!(most_colorful(colors) < 0.1, "{theme:?}: {colors:?}");
    }
}

/// How many visualizers the window draws now.
fn visualizers(cx: &mut VisualTestContext) -> usize {
    find(cx, "block-0");
    cx.update(|window, _| window.painted_visualizers().len())
}

/// As Settings say, a sound plays over no visualizer, and its quality
/// doesn't show, while the rest does.
#[gpui::test]
fn settings_take_a_sounds_speaker_and_quality_away(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["tune.flac"], false);
    assert_eq!(visualizers(&mut cx), 1, "the speaker");
    assert!(shows(&mut cx, "sound-quality"));

    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.music_mode.visualizer = Visualizer::None;
        });
    });
    assert_eq!(visualizers(&mut cx), 0);
    assert!(shows(&mut cx, "sound-quality"));

    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.music_mode.show_quality = false));
    assert!(!shows(&mut cx, "sound-quality"));
    for selector in ["sound-title", "sound-artist", "sound-album"] {
        assert!(shows(&mut cx, selector), "{selector}");
    }
    assert_eq!(visualizers(&mut cx), 0);

    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.music_mode.visualizer = Visualizer::Speaker;
        });
    });
    assert_eq!(visualizers(&mut cx), 1);
}

/// The waves the window draws, each its bounds and shader.
fn waves(cx: &mut VisualTestContext) -> Vec<(Bounds<Pixels>, VisualizerShader)> {
    find(cx, "block-0");
    let painted = cx.update(|window, _| window.painted_visualizers());
    painted
        .into_iter()
        .map(|(bounds, shader, _)| (bounds, shader))
        .collect()
}

/// As Settings say, a sound plays over a wave and its echo, from edge to
/// edge under its lines, down to the bottom of its block. At its highest
/// its line is under the lowest of them, and at rest above the controls.
#[gpui::test]
fn a_sound_plays_over_a_wave_between_its_lines_and_the_controls(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.music_mode.visualizer = Visualizer::Wave;
            s.controls = ControlsVisibility::Always;
        });
    });
    open(window, &mut cx, &["tune.flac"], false);
    for (width, height) in [(900., 640.), (320., 700.), (1600., 420.), (360., 240.)] {
        cx.simulate_resize(size(px(width), px(height)));
        let block = find(&mut cx, "block-0");
        let [echo, line] = waves(&mut cx).try_into().unwrap();
        for (bounds, shader) in [echo, line] {
            assert_eq!(
                (bounds.left(), bounds.right()),
                (block.left(), block.right())
            );
            assert_eq!(bounds.bottom(), block.bottom(), "{width}×{height}");
            let VisualizerShader::Wave { rest, headroom, .. } = shader else {
                panic!("{shader:?}");
            };
            assert!(bounds.bottom() - rest <= find(&mut cx, "controls-panel").top());
            let lowest = find(&mut cx, "sound-quality").bottom();
            assert!(bounds.top() + headroom >= lowest, "{width}×{height}");
        }
    }
}

/// It moves as its bands do, its echo behind it, and a video has none.
#[gpui::test]
fn a_sounds_wave_moves_with_its_bands(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.music_mode.visualizer = Visualizer::Wave;
        });
    });
    open(window, &mut cx, &["tone.m4a", "clip.mp4"], false);
    let block = window
        .read_with(&cx, |player_window, _| player_window.blocks()[0].clone())
        .unwrap();
    let view = view_of(window, &block, &cx);
    let heights = |cx: &mut VisualTestContext| {
        waves(cx).into_iter().map(|(_, shader)| match shader {
            VisualizerShader::Wave { heights, .. } => heights,
            shader => panic!("{shader:?}"),
        })
    };
    let all: Vec<_> = heights(&mut cx).collect();
    assert_eq!(all, [[0.; BANDS]; 2], "the sound's alone, paused, at rest");

    view.update(&mut cx, |view, cx| {
        view.set_wave(std::array::from_fn(|band| band as f32 / BANDS as f32), 5);
        cx.notify();
    });
    let [echo, line]: [[f32; BANDS]; 2] = heights(&mut cx).collect::<Vec<_>>().try_into().unwrap();
    assert!(line.is_sorted() && line[BANDS - 1] > 0.3, "{line:?}");
    assert!(echo[BANDS - 1] > 0. && echo[BANDS - 1] < line[BANDS - 1]);
}
