//! What fills a block: the video; for audio, Music Mode: cover art, the
//! file's tags and quality, over a visualizer and a blur of the cover, as
//! Settings say; or a line on what is happening (opening, an error).

use gpui::prelude::*;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, App, Background, Bounds, ContentTransform, Corners, ObjectFit, Pixels, RenderImage,
    SharedString, Upscaling, canvas, checkerboard, div, fill, img, relative, rgb,
};

use super::block::Block;
use super::block_view::BlockView;
use super::controls_view;
use super::cover_background;
use super::sound::SoundLines;
use super::visualizer::speaker;
use crate::settings::{MusicMode, Rgb, Settings, Transparency, Visualizer};
use media::Picture;
use media::decoder::MediaInfo;
use media::framing::Framing;
use media::hdr::ToneMapping;
use ui::components::{ComponentSize, Icon};
use ui::theme::panel;
use ui::theme::player::{
    CHECKER_GREYS, CHECKER_SQUARE, COVER_BACKGROUND_SCRIM, COVER_MIN_SIZE, ERROR_MAX_WIDTH,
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
            return div()
                .flex()
                .flex_col()
                .items_center()
                .gap_1()
                .max_w(ERROR_MAX_WIDTH)
                .px_4()
                .text_center()
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.danger)
                        .child(if player.is_network() {
                            "Can't play this stream"
                        } else {
                            "Can't play this file"
                        }),
                )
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
            let tone = block.tone_mapping();
            let upscaling = block.upscaling().drawn();
            let under = player
                .info()
                .is_some_and(|info| info.alpha)
                .then(|| Under::of(cx.global::<Settings>()));
            return picture(
                frame,
                framing,
                cover,
                Drawn { tone, upscaling },
                under,
                os::feed(player),
                self.picture_bounds.clone(),
            );
        }
        match block.shown_info() {
            Some((info, title)) if !info.has_video => {
                let mode = cx.global::<Settings>().music_mode;
                self.render_audio(block, theme, &info, title, mode)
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
    fn render_audio(
        &self,
        block: &Block,
        theme: &Theme,
        info: &MediaInfo,
        title: &SharedString,
        mode: MusicMode,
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
            .children(
                (self.cover_background.shown())
                    .filter(|_| mode.cover_background)
                    .map(|image| render_cover_background(image, theme)),
            )
            .map(|this| match mode.visualizer {
                Visualizer::None => this,
                Visualizer::Speaker => {
                    this.child(speaker(self.level, self.cover_colors.on(theme), theme))
                }
                Visualizer::Wave => {
                    let colors = self.cover_colors.on(theme);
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
                    .child(render_cover(block, theme))
                    .child(lines),
            )
            .into_any_element()
    }
}

/// The blur of a sound file's cover, filling its block behind the rest,
/// its border cut off past the edges, under a little of the block's color,
/// so that the text on it stays readable.
fn render_cover_background(image: Arc<RenderImage>, theme: &Theme) -> impl IntoElement {
    div()
        .debug_selector(|| "sound-cover-background".into())
        .absolute()
        .inset_0()
        .overflow_hidden()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, (), window, _| {
                    let drawn = cover_background::drawn_at(bounds, image.size(0));
                    let _ = window.paint_image(drawn, Corners::default(), image, 0, false);
                },
            )
            .size_full(),
        )
        .child(
            div()
                .absolute()
                .inset_0()
                .bg(theme.block.opacity(COVER_BACKGROUND_SCRIM)),
        )
}

/// `block`'s cover art, or a circle standing in for it once it's known
/// there's none, square, and as large as fits with the rest under it,
/// between where the header and the controls go.
fn render_cover(block: &Block, theme: &Theme) -> impl IntoElement {
    let artwork = match block.cover() {
        Some(cover) => Some(
            img(cover)
                .debug_selector(|| "sound-cover-art".into())
                .size_full()
                .object_fit(ObjectFit::Contain)
                .superellipse(ComponentSize::Medium.pick(radius::MENU))
                .into_any_element(),
        ),
        None if !block.player().cover_known() => None,
        None => Some(
            div()
                .debug_selector(|| "sound-no-cover".into())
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
        ),
    };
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
                let [first, second] = CHECKER_GREYS.map(rgb);
                Some(checkerboard(first, second, CHECKER_SQUARE))
            }
            Self::Color(color) => Some(rgb(color.0).into()),
            Self::Nothing => None,
        }
    }
}

/// How a block draws its frame: HDR tone mapped, and scaled up.
#[derive(Clone, Copy)]
struct Drawn {
    tone: ToneMapping,
    upscaling: Upscaling,
}

/// The frame, framed as `framing` says (as it is without), fitted in the
/// block or covering it, tone mapped and scaled up as `how` says, over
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
                Some(framing) => (framing.fit(bounds, cover), framing.content()),
                None => (bounds, ContentTransform::IDENTITY),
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
                    how.tone,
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
