//! The content that fills a block.
//!
//! For a video, this is the picture. For sound, it is Music Mode: the cover
//! art, the tags and the quality of the file. Depending on Settings, a
//! visualizer and a blurred cover are behind them. While a file opens or after
//! an error, the block shows a line of text.

use gpui::prelude::*;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui::{
    AnyElement, App, Background, Bounds, Content, Corners, ObjectFit, Pixels, RenderImage,
    SharedString, Upscaling, canvas, checkerboard, div, fill, img, relative, rgb,
};

use super::block::Block;
use super::block_view::BlockView;
use super::controls_view;
use super::cover_background;
use super::cover_turn::{self, Side};
use super::sound::SoundLines;
use super::visualizer::speaker;
use crate::settings::{MusicMode, Rgb, Settings, Transparency, Visualizer};
use media::Picture;
use media::decoder::MediaInfo;
use media::framing::Framing;
use media::picture::Look;
use media::sphere::Facing;
use media::zoom::{Room, Zoom};
use ui::components::{ComponentSize, Icon};
use ui::theme::panel;
use ui::theme::player::{
    CHECKER_GRAYS, CHECKER_SQUARE, COVER_BACKGROUND_SCRIM, COVER_MIN_SIZE, ERROR_MAX_WIDTH,
    NO_COVER_ICON_SCALE, NO_COVER_SCALE, PIP_ICON, SOUND_SIDES,
};
use ui::theme::{Theme, radius};

#[cfg(target_os = "macos")]
#[path = "content_view+macos.rs"]
mod os;
#[cfg(not(target_os = "macos"))]
#[path = "content_view+linux.rs"]
mod os;

impl BlockView {
    /// What fills `block`: `framing` is how the video shows, `cover`
    /// whether it fills the block.
    pub(super) fn render_content(
        &self,
        block: &Block,
        theme: &Theme,
        framing: Option<Framing>,
        cover: bool,
        cx: &App,
    ) -> AnyElement {
        let player = block.player();
        if let Some(error) = player.error() {
            let (heading, color) = match (block.is_held(), player.is_network()) {
                (true, _) => ("Not opened", theme.text),
                (false, true) => ("Can't play this stream", theme.danger),
                (false, false) => ("Can't play this file", theme.danger),
            };
            return div()
                .flex()
                .flex_col()
                .items_center()
                .gap_1()
                .max_w(ERROR_MAX_WIDTH)
                .px_4()
                .text_center()
                .child(div().text_sm().text_color(color).child(heading))
                .child(div().text_xs().text_color(theme.text_muted).child(error))
                .into_any_element();
        }
        if self.in_picture_in_picture() {
            return div()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .child(Icon::new("pip").size(PIP_ICON).color(theme.text_muted))
                .into_any_element();
        }
        if let Some(frame) = player.frame() {
            let look = block.look();
            let upscaling = block.upscaling().drawn();
            let (zoom, facing) = (block.zoom(), block.facing());
            let under = player
                .info()
                .is_some_and(|info| info.alpha)
                .then(|| Under::of(cx.global::<Settings>()));
            return picture(
                frame,
                framing,
                cover,
                Drawn {
                    look,
                    upscaling,
                    zoom,
                    facing,
                },
                under,
                os::feed(player),
                self.picture_bounds.clone(),
            );
        }
        match block.shown_info() {
            Some((info, title)) if !info.has_video => {
                let mode = cx.global::<Settings>().music_mode;
                self.render_audio(block, theme, &info, title, mode, ui::now(cx))
            }
            _ => div()
                .text_sm()
                .text_color(theme.text_muted)
                .child(if player.is_network() {
                    "Connecting…"
                } else {
                    "Opening…"
                })
                .into_any_element(),
        }
    }

    /// Audio-only files get their cover art (or a circle standing in for
    /// it), their tags, or else `title`, and their quality if `mode` says,
    /// over the visualizer it picks: a speaker whose cone moves with the
    /// level, a wave in the cover's colors that moves with its pitches, or
    /// none; and over a blur of the cover, if `mode` says and there is one.
    /// The cover, its colors and its blur are as far into the next file's as
    /// they are at `now`.
    fn render_audio(
        &self,
        block: &Block,
        theme: &Theme,
        info: &MediaInfo,
        title: &SharedString,
        mode: MusicMode,
        now: Instant,
    ) -> AnyElement {
        let SoundLines {
            title,
            artist,
            album,
            quality,
        } = SoundLines::of(info, block.tags(info), title);
        let line = |selector: &'static str, text: String| {
            div()
                .debug_selector(move || selector.into())
                .max_w_full()
                .truncate()
                .text_xs()
                .text_color(theme.text_muted)
                .child(SharedString::from(text))
        };
        let controls = controls_view::height(info.live);
        let lines = div()
            .flex()
            .flex_col()
            .items_center()
            .gap_0p5()
            .max_w_full()
            .child(
                div()
                    .debug_selector(|| "sound-title".into())
                    .max_w_full()
                    .truncate()
                    .text_sm()
                    .text_color(theme.text)
                    .child(title),
            )
            .children(artist.map(|artist| line("sound-artist", artist).text_color(theme.text)))
            .children(album.map(|album| line("sound-album", album)))
            .children(
                quality
                    .filter(|_| mode.show_quality)
                    .map(|quality| line("sound-quality", quality)),
            );
        let background = self.cover_background.shown(now);
        // From the bottom up, so that the wave, at the bottom, is drawn
        // under the lines its glow reaches. In a small block it's the wave's
        // room that goes first.
        div()
            .size_full()
            .flex()
            .flex_col_reverse()
            .gap_3()
            .px(SOUND_SIDES)
            .pt(panel::TOP)
            .pb(controls)
            .when(!background.is_empty(), |this| {
                this.child(render_cover_background(background, theme))
            })
            .map(|this| match mode.visualizer {
                Visualizer::None => this,
                Visualizer::Speaker => {
                    let colors = self.cover_colors.on(theme, now);
                    this.child(speaker(self.level, colors, theme))
                }
                Visualizer::Wave => {
                    let colors = self.cover_colors.on(theme, now);
                    this.child((self.wave).render(colors, controls, SOUND_SIDES, theme))
                }
            })
            .child(
                div()
                    .flex()
                    .flex_1()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .child(render_cover(self.cover_turn.at(now), theme))
                    .child(lines),
            )
            .into_any_element()
    }
}

/// The blur of a sound file's cover, filling its block behind the rest,
/// its border cut off past the edges, under a little of the block's color,
/// so that the text on it stays readable; or, as it fades into the next
/// one's, each of `images`, from the bottom up, as much of it as it says.
pub(super) fn render_cover_background(
    images: Vec<(Arc<RenderImage>, f32)>,
    theme: &Theme,
) -> impl IntoElement {
    let layer = |(image, opacity): (Arc<RenderImage>, f32)| {
        let drawn = canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let drawn = cover_background::drawn_at(bounds, image.size(0));
                let _ = window.paint_image(drawn, Corners::default(), image, 0, false);
            },
        );
        (div().absolute().inset_0().opacity(opacity)).child(drawn.size_full())
    };
    div()
        .debug_selector(|| "sound-cover-background".into())
        .absolute()
        .inset_0()
        .overflow_hidden()
        .children(images.into_iter().map(layer))
        .child(
            div()
                .absolute()
                .inset_0()
                .bg(theme.block.opacity(COVER_BACKGROUND_SCRIM)),
        )
}

/// A block's cover art, or a circle standing in for it once it's known
/// there's none, square, and as large as fits with the rest under it,
/// between where the header and the controls go. It's the side `facing`, as
/// far turned as that says (`CoverTurn::at`), where any does; the circle
/// fades in place of turning.
fn render_cover(facing: Option<(&Side, f32)>, theme: &Theme) -> impl IntoElement {
    let artwork = facing.map(|(side, turned)| match side {
        Some(cover) => {
            let cover = img(cover.clone())
                .debug_selector(|| "sound-cover-art".into())
                .size_full()
                .object_fit(ObjectFit::Contain)
                .superellipse(ComponentSize::Medium.pick(radius::MENU))
                .into_any_element();
            if turned == 0. {
                cover
            } else {
                render_turned(cover, turned)
            }
        }
        None => div()
            .debug_selector(|| "sound-no-cover".into())
            .opacity(turned.cos())
            .flex()
            .items_center()
            .justify_center()
            .size(relative(NO_COVER_SCALE))
            .rounded_full()
            .bg(theme.surface_hover)
            .child(
                Icon::new("music")
                    .size(relative(NO_COVER_ICON_SCALE))
                    .color(theme.accent)
                    .debug_selector("sound-no-cover-icon"),
            )
            .into_any_element(),
    });
    // It grows into the room the rest leaves, no wider than the block.
    // Square: its least and most widths make its least and most heights,
    // and something as wide as it is tall in it makes it as wide.
    div()
        .debug_selector(|| "sound-cover".into())
        .relative()
        .flex()
        .flex_1()
        .min_h(COVER_MIN_SIZE)
        .max_w_full()
        .map(square)
        .child(div().h_full().map(square))
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .children(artwork),
        )
}

/// `cover`, filling its room, `turned` about its vertical axis, in radians.
fn render_turned(mut cover: AnyElement, turned: f32) -> AnyElement {
    canvas(
        move |room, window, cx| {
            cover.prepaint_as_root(room.origin, room.size.into(), window, cx);
            cover
        },
        move |room, mut cover, window, cx| {
            let projection = cover_turn::projection(room, turned);
            window.with_projection(projection, |window| cover.paint(window, cx));
        },
    )
    .size_full()
    .into_any_element()
}

/// `element` as wide as it is tall.
fn square<E: Styled>(mut element: E) -> E {
    element.style().aspect_ratio = Some(1.);
    element
}

/// What a picture with alpha is drawn over, as Settings say.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Under {
    Checkerboard,
    Color(Rgb),
    /// Nothing: what's behind the window shows through it.
    Nothing,
}

impl Under {
    pub(super) fn of(settings: &Settings) -> Self {
        match settings.transparency {
            Transparency::Checkerboard => Self::Checkerboard,
            Transparency::Color => Self::Color(settings.transparency_color),
            Transparency::SeeThrough => Self::Nothing,
        }
    }

    /// What's painted under the picture: none for nothing.
    pub(super) fn background(self) -> Option<Background> {
        match self {
            Self::Checkerboard => {
                let [first, second] = CHECKER_GRAYS.map(rgb);
                Some(checkerboard(first, second, CHECKER_SQUARE))
            }
            Self::Color(color) => Some(rgb(color.0).into()),
            Self::Nothing => None,
        }
    }
}

/// How a block draws its frame: HDR tone mapped, scaled up, zoomed into, and
/// looking somewhere in 360° video.
#[derive(Clone, Copy)]
struct Drawn {
    look: Look,
    upscaling: Upscaling,
    zoom: Zoom,
    facing: Facing,
}

/// The frame, framed as `framing` says (as it is without), fitted in the
/// block or covering it, tone mapped, scaled up and zoomed as `how` says, over
/// what `under` says if it has alpha; its frames from `feed` from then on,
/// where they're drawn off the main thread. Where it goes is kept in
/// `drawn_at`.
fn picture(
    frame: Picture,
    framing: Option<Framing>,
    cover: bool,
    how: Drawn,
    under: Option<Under>,
    feed: os::Feed,
    drawn_at: Rc<Cell<Option<Bounds<Pixels>>>>,
) -> AnyElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let (shown, content) = match framing {
                Some(framing) => {
                    let fitted = framing.fit(bounds, cover);
                    let area = (bounds.size.width.into(), bounds.size.height.into());
                    let content = framing.seen(how.facing, &how.zoom, area);
                    // A view into a sphere fills the block at any zoom.
                    let picture = match content.is_sphere() {
                        true => fitted,
                        false => how.zoom.picture(&Room { bounds, fitted }),
                    };
                    (picture, content)
                }
                None => (bounds, Content::default()),
            };
            let drawn = bounds.intersect(&shown);
            drawn_at.set(Some(drawn));
            let background = under.and_then(Under::background);
            match (under, background) {
                (_, Some(background)) => window.paint_quad(fill(drawn, background)),
                (Some(Under::Nothing), None) => window.paint_hole(drawn, Corners::default()),
                _ => {}
            }
            match frame {
                Picture::Image(image) => {
                    let corners = Corners::default();
                    let _ = window.paint_image_upscaled(
                        shown,
                        corners,
                        0.,
                        image,
                        0,
                        false,
                        content,
                        how.upscaling,
                    );
                }
                Picture::Frame(frame) => os::paint(
                    window,
                    shown,
                    frame,
                    how.look,
                    content,
                    how.upscaling,
                    background,
                    &feed,
                ),
            }
        },
    )
    .size_full()
    .into_any_element()
}

#[cfg(test)]
#[path = "tests/content_view.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/content_view_samples.rs"]
mod samples;
