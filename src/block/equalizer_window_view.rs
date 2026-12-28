//! The view of the equalizer in a window of its own (`equalizer_window`).
//!
//! The window shows the [`EqualizerView`] of the block, which Settings also
//! show for all blocks. Its title is the name of the file, and its background
//! is that of the block: the blur of the cover of a sound file, if Music Mode
//! fills the block with it.

use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    App, Context, Entity, FocusHandle, KeyDownEvent, Pixels, RenderImage, SharedString, Size,
    Subscription, WeakEntity, Window, div,
};

use super::block::Block;
use super::content_view::render_cover_background;
use super::cover_background::CoverBackground;
use super::equalizer_view::{Edits, EqualizerView};
use super::graveyard::Graveyard;
use super::side::{self, Side, SideView};
use crate::api::Run;
use crate::id::Id;
use crate::settings::Settings;
use media::Picture;
use ui::focus;
use ui::frame::{framed, title_bar};
use ui::theme::Theme;
use ui::theme::equalizer::{TOP, WINDOW_MIN_SIZE, WINDOW_SIZE};
use ui::theme::motion::COVER_TURN;
use ui::theme::text::TextStyle;

/// The window's, whose controls take the keys that type (`hotkeys`).
const CONTEXT: &str = "EqualizerWindow";

/// The view of an equalizer window.
pub struct EqualizerWindowView {
    block: WeakEntity<Block>,
    id: Id,
    /// Its window's title, as last set.
    title: SharedString,
    controls: Entity<EqualizerView>,
    /// The blur of the cover that fills the block, and the window.
    cover_background: CoverBackground,
    /// Those that no longer show.
    graveyard: Graveyard,
    /// The window's, which takes the keys once it's in front.
    focus_handle: FocusHandle,
    /// Gives it the keys as it comes to the front.
    _activation: Subscription,
    /// Forgets that Tab goes through its controls.
    _navigated: Subscription,
    /// Closes it as its block closes.
    _closes: Subscription,
}

impl SideView for EqualizerWindowView {
    const NAME: &'static str = "Equalizer";
    const SIZE: Size<Pixels> = WINDOW_SIZE;
    const MIN_SIZE: Size<Pixels> = WINDOW_MIN_SIZE;

    fn side(block: &mut Block) -> &mut Side<Self> {
        block.equalizer_window_side()
    }

    fn new(
        block: &Entity<Block>,
        title: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let closes = side::follow(block, window, cx);
        focus::navigate(window, cx);
        let id = window.window_handle().window_id();
        // Opened, it leaves the keys with the video.
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() && window.focused(cx).is_none() {
                window.focus(&this.focus_handle);
            }
        });
        let controls = Edits::Block(block.downgrade());
        Self {
            block: block.downgrade(),
            id: block.read(cx).id(),
            title,
            controls: cx.new(|cx| EqualizerView::new(controls, cx)),
            cover_background: CoverBackground::default(),
            graveyard: Graveyard::new(cx.background_executor()),
            focus_handle: cx.focus_handle(),
            _activation: activation,
            _navigated: cx.on_release(move |_, cx| focus::forget(id, cx)),
            _closes: closes,
        }
    }
}

impl EqualizerWindowView {
    /// Tab goes to the next control, and ⇧Tab to the one before.
    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let modifiers = event.keystroke.modifiers;
        if event.keystroke.key == "tab" && !(modifiers.secondary() || modifiers.alt) {
            focus::tab(!modifiers.shift, window, cx);
            cx.stop_propagation();
        }
    }

    /// The blur of the cover of the sound file its block plays, where that
    /// fills the block, from the bottom up as one fades into the next. It asks
    /// for the next frame while they do.
    fn follow_cover(&mut self, window: &mut Window, cx: &App) -> Vec<(Arc<RenderImage>, f32)> {
        let (now, over) = (ui::now(cx), ui::motion::duration(COVER_TURN, cx));
        let block = self.block.upgrade();
        let block = block.as_ref().map(|block| block.read(cx));
        let sound = block.filter(|block| {
            let info = block.shown_info();
            cx.global::<Settings>().music_mode.cover_background
                && info.is_some_and(|(info, _)| !info.has_video)
        });
        let gone = match sound {
            None => self.cover_background.take(),
            Some(block) if block.cover().is_some() || block.player().cover_known() => {
                let cover = block.cover();
                self.cover_background.follow(cover.as_deref(), now, over)
            }
            // What shows stays till it's known whether the file has a cover.
            Some(_) => Vec::new(),
        };
        for gone in gone {
            self.graveyard.bury(Picture::Image(gone));
        }
        if self.graveyard.collect(window) || self.cover_background.fading(now) {
            window.request_animation_frame();
        }
        self.cover_background.shown(now)
    }
}

impl Render for EqualizerWindowView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        let name = self.block.upgrade().map(|block| {
            let block = block.read(cx);
            let title = side::title::<Self>(block);
            if title != self.title {
                window.set_window_title(&title);
                self.title = title;
            }
            block.header_title()
        });
        let top = title_bar(name.clone(), true, window).or_else(|| {
            // The traffic lights are in it, and the name is between them.
            cfg!(target_os = "macos").then(|| {
                div()
                    .debug_selector(|| "equalizer-title".into())
                    .flex_none()
                    .h(TOP)
                    .px(TOP * 2.)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_title()
                    .child(div().truncate().children(name))
            })
        });
        let background = self.follow_cover(window, cx);
        let sheet = self.controls.update(cx, |view, cx| view.name_sheet(cx));
        let content = div()
            .id("equalizer-content")
            .key_context(CONTEXT)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::key_down))
            .on_action(cx.listener(|this, Run(invocation): &Run, _, cx| {
                side::run(invocation, this.id, cx);
            }))
            // The mouse takes the ring away till keys move again.
            .capture_any_mouse_down(|_, window, cx| focus::hide_ring(window, cx))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.block)
            .text_color(theme.text)
            .font_family(theme.font.clone())
            .when(!background.is_empty(), |this| {
                this.child(render_cover_background(background, &theme))
            })
            .children(top)
            .child(
                div()
                    .id("equalizer-window")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .px_3()
                    .pb_3()
                    .when(!cfg!(target_os = "macos"), |this| this.pt_3())
                    .child(self.controls.clone()),
            )
            .children(sheet);
        framed(content, true, window, &theme)
    }
}

#[cfg(test)]
#[path = "tests/equalizer_window_view.rs"]
mod tests;
