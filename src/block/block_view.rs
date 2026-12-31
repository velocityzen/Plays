//! The view that draws a block.
//!
//! It draws the picture or the cover art, and the subtitles. Over them it
//! draws a header with the file name (`BlockHeaderView`), the controls
//! (`BlockControlsView`), and notes about what a shortcut did. Each part is in
//! its own file, and `render` puts them together. The view holds only what is
//! needed to draw. What the block plays, and how, is in its [`Block`].

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    AnyElement, AnyWindowHandle, App, Bounds, ClickEvent, Context, CursorStyle, DispatchPhase, Div,
    Entity, EntityId, EventEmitter, HitboxBehavior, Hsla, MouseButton, MouseDownEvent,
    MouseMoveEvent, Pixels, Point, Stateful, Subscription, Window, black, canvas, div,
};
use subtitles::{CueContent, Showing};

use super::block::{Block, BlockEvent, PictureInPicture};
use super::controls_view::{self, BlockControlsView};
use super::cover_background::CoverBackground;
use super::cover_colors::CoverColors;
use super::cover_turn::CoverTurn;
use super::graveyard::Graveyard;
use super::header_view::BlockHeaderView;
use super::pip::PipSession;
use super::swipe_view::{Swipe, watch_swipes};
use super::visualizer::Wave;
use super::zoom_view::{Hold, hold_picture, watch_pinches};
use crate::api::Run;
use crate::hooks::Unhooked;
use crate::settings::{
    BlockFocus, ControlsVisibility, OverVideo, Settings, SubtitleStyle, Transparency, Visualizer,
};
use media::Picture;
use media::decoder::MediaInfo;
use media::framing::Framing;
use media::picture::PictureId;
use ui::components::Panel;
use ui::fade::{Fade, Fades};
use ui::theme::Theme;
use ui::theme::motion::{COVER_TURN, LEVEL_FALLOFF};

/// An event that the view of a block sends to its window.
///
/// The controls do not use these events. They run commands (`send`).
pub enum BlockViewEvent {
    /// The mouse moved over the block, or clicked it. Shortcuts apply to this
    /// block from now on.
    Activate,
    /// The block was clicked. The command Go Back One Block can return to it.
    Pressed,
    /// The picture was clicked once.
    ///
    /// If no second click or move follows in the double-click time, the
    /// header, the controls and the pointer hide until the mouse moves. If the
    /// click brought the block or its window to the front (`to_front`), they
    /// stay until the mouse rests.
    PictureClicked { to_front: bool },
    /// The block started or stopped showing what is behind the window
    /// (`BlockView::see_through`).
    SeeThrough,
    /// Something changed that the menus show about the block
    /// (`BlockEvent::Changed`).
    Changed,
}

/// The place of a block in its window, and the state of the mouse.
///
/// The window sets it with [`BlockView::set_layout`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockLayout {
    /// Whether shortcuts apply to this block.
    ///
    /// This is the block that the mouse last moved over or clicked, or that
    /// the keyboard selected.
    pub active: bool,
    /// Whether a ring marks the block.
    ///
    /// The ring shows after the keyboard selected this block among others,
    /// until the mouse moves.
    pub focus_ring: bool,
    /// The block that came to the front when it opened, until another block
    /// comes to the front.
    pub opened: Option<EntityId>,
    /// Whether the block fills the grid and hides the other blocks.
    pub maximized: bool,
    /// Whether this is the only block in its window. It then cannot be
    /// maximized in the grid or moved to a new window.
    pub alone: bool,
    /// Whether the block floats over the others. The user moves it by its
    /// picture or its header.
    pub floating: bool,
    /// Whether the block is in the top left corner of the window, where macOS
    /// shows the traffic lights.
    pub top_left: bool,
    /// Whether the mouse is in the window.
    ///
    /// The controls show only while the mouse is over the block. If the mouse
    /// rests (`mouse_idle`), they hide, unless it is on the header or the
    /// controls.
    pub mouse_in_window: bool,
    pub mouse_idle: bool,
    /// Whether the user resizes the window now. The controls then show until
    /// the mouse rests, wherever the mouse is.
    pub resizing: bool,
    /// Whether the window shows only video. The panels, the notes and the Skip
    /// button are then hidden.
    pub video_only: bool,
}

/// The view that draws a [`Block`] in its window.
pub struct BlockView {
    /// What it draws.
    pub(super) block: Entity<Block>,
    /// The window it's in, where Picture in Picture opens from.
    window: AnyWindowHandle,
    pub(super) graveyard: Graveyard,
    /// The sound's level, from 0 to 1, falling from where it was as the
    /// speaker shows it.
    pub(super) level: f32,
    /// The wave its pitches make, where that shows.
    pub(super) wave: Wave,
    /// The frame handed to gpui in the last render (and so maybe in use on the GPU).
    drawn: Option<PictureId>,
    /// The subtitles handed to gpui in the last render.
    pub(super) cues: Showing,
    /// Where the picture was last drawn in the window, for Picture in
    /// Picture to open from.
    pub(super) picture_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Picture in Picture, while it is open or opening.
    pub(super) pip: Option<PipSession>,
    /// Where it is in its window, as the window last said.
    pub(super) layout: BlockLayout,
    pub(super) header: BlockHeaderView,
    pub(super) controls: BlockControlsView,
    /// The mouse is over the block, as last drawn: the header and controls
    /// show while it is (`watch_hover`).
    pub(super) hovered: bool,
    /// The mouse was over it as another block opened in front, and hasn't
    /// left it since: moving over it leaves that one in front.
    stays_behind: bool,
    /// How far in the header and controls are, fading as they show and
    /// hide.
    bars: Fade,
    /// How far in what's over the video is, fading out as its window shows
    /// video only and in after.
    overlays: Fade,
    /// Where the picture or the header was pressed, while that may yet move
    /// the window.
    pub(super) window_press: Option<Point<Pixels>>,
    /// What swipes over it, while it does.
    pub(super) swipe: Option<Swipe>,
    /// The left button held on its picture, zoomed.
    pub(super) hold: Option<Hold>,
    /// The last press brought the block, or its window, in front: it
    /// wasn't the one shortcuts went to, or the window wasn't active.
    pressed_to_front: bool,
    /// Drawing it panicked, while the file it had opened then (counted by
    /// `Playback::openings`) is open: it shows why, and only that.
    pub(super) drawing_failed: Option<u64>,
    /// It shows what's behind the window where its video is see-through,
    /// as last drawn.
    see_through: bool,
    /// The cover it shows, a sound file's, as it turns over into the next.
    pub(super) cover_turn: CoverTurn,
    /// The blur of the cover it shows, a sound file's, that fills it, as
    /// Music Mode says.
    pub(super) cover_background: CoverBackground,
    /// That cover's colors, where a visualizer glows in them.
    pub(super) cover_colors: CoverColors,
    /// What it tells a test, and asks of it: in one, how many times it
    /// moved its window and was rendered, and what drawing it panics with.
    pub(crate) hooks: Hooked,
    _block: [Subscription; 2],
}

impl EventEmitter<BlockViewEvent> for BlockView {}

impl BlockView {
    /// Creates the view that draws `block` in `window`. The view releases its
    /// pictures through `graveyard`.
    pub fn new(
        block: Entity<Block>,
        graveyard: Graveyard,
        window: AnyWindowHandle,
        cx: &mut Context<Self>,
    ) -> Self {
        let observed = cx.observe(&block, |this, block, cx| {
            // The picture plays on the device it casts to now, not here.
            if this.pip.is_some() && block.read(cx).casts_picture() {
                this.close_picture_in_picture(cx);
            }
            cx.notify();
        });
        let heard = cx.subscribe(&block, |this, _, event, cx| this.on_block_event(event, cx));
        Self {
            block,
            window,
            graveyard,
            level: 0.0,
            wave: Wave::default(),
            drawn: None,
            cues: Showing::default(),
            picture_bounds: Rc::default(),
            pip: None,
            layout: BlockLayout {
                active: false,
                focus_ring: false,
                opened: None,
                maximized: false,
                alone: true,
                floating: false,
                top_left: false,
                mouse_in_window: true,
                mouse_idle: false,
                resizing: false,
                video_only: false,
            },
            header: BlockHeaderView::default(),
            controls: BlockControlsView::default(),
            hovered: false,
            stays_behind: false,
            bars: Fade::default(),
            overlays: Fade::new(true),
            window_press: None,
            swipe: None,
            hold: None,
            pressed_to_front: false,
            drawing_failed: None,
            see_through: false,
            cover_turn: CoverTurn::default(),
            cover_background: CoverBackground::default(),
            cover_colors: CoverColors::default(),
            hooks: Hooked::default(),
            _block: [observed, heard],
        }
    }

    /// Run `command` on its block, given `args` (null for none), once the
    /// event is handled: what its controls do.
    pub(super) fn send(&self, command: &str, args: serde_json::Value, cx: &mut App) {
        let id = self.block.read(cx).id();
        super::block::send(id, command, args, cx);
    }

    /// Run on its block what `run` runs on the block in front, as a menu
    /// item does.
    pub(super) fn send_run(&self, Run(invocation): Run, cx: &mut App) {
        self.send(&invocation.command, invocation.args, cx);
    }

    fn on_block_event(&mut self, event: &BlockEvent, cx: &mut Context<Self>) {
        match event {
            BlockEvent::Reopened(pictures) => {
                // What it drew of the file it played goes, and with it what
                // was open over it.
                self.close_picture_in_picture(cx);
                self.swipe = None;
                self.hold = None;
                for picture in pictures {
                    self.graveyard.bury(picture.clone());
                }
                for cue in std::mem::take(&mut self.cues).iter() {
                    self.bury_cue(cue);
                }
                self.drawn = None;
                self.level = 0.0;
                self.wave = Wave::default();
                self.controls.tracks_menu.close_now();
                cx.notify();
            }
            BlockEvent::PictureInPicture(false) => self.close_picture_in_picture(cx),
            BlockEvent::CastTo => {
                self.controls.cast_menu.set_open(false, cx);
                cx.notify();
            }
            BlockEvent::Changed => cx.emit(BlockViewEvent::Changed),
            // It opens from the window the block is in, once the event is
            // handled.
            BlockEvent::PictureInPicture(true) => {
                let (window, view) = (self.window, cx.weak_entity());
                cx.defer(move |cx| {
                    window
                        .update(cx, |_, window, cx| {
                            view.update(cx, |view, cx| view.open_picture_in_picture(window, cx))
                        })
                        .ok();
                });
            }
        }
    }

    /// Sets the place of the block in its window, and the state of the mouse.
    /// The view is drawn again if they changed.
    pub fn set_layout(&mut self, layout: BlockLayout, cx: &mut Context<Self>) {
        if self.layout.opened != layout.opened {
            self.stays_behind = layout.opened.is_some() && self.hovered;
        }
        if self.layout != layout {
            self.layout = layout;
            cx.notify();
        }
    }

    /// Release a frame that is no longer current. Only frames that were rendered
    /// can be in use on the GPU; the rest are simply dropped.
    pub(super) fn retire(&mut self, picture: Picture) {
        if self.drawn == Some(picture.id()) {
            self.drawn = None;
            self.graveyard.bury(picture);
        }
    }

    /// Show `cues` from now on. Bitmap subtitles that go off screen are
    /// released like frames.
    pub(super) fn show_cues(&mut self, cues: Showing) {
        if Arc::ptr_eq(&self.cues, &cues) {
            return;
        }
        for old in std::mem::replace(&mut self.cues, cues).iter() {
            if !self.cues.iter().any(|cue| Arc::ptr_eq(cue, old)) {
                self.bury_cue(old);
            }
        }
    }

    fn bury_cue(&self, cue: &CueContent) {
        for bitmap in &cue.bitmaps {
            self.graveyard
                .bury(Picture::Image(bitmap.image.render_image()));
        }
    }

    /// Advances playback while the window does not draw, for example when it
    /// is minimized.
    ///
    /// This also starts the next file after the end of the current one, and
    /// releases the pictures that are no longer needed
    /// (`Block::background_tick`).
    pub fn background_tick(&mut self, cx: &mut Context<Self>) {
        self.tick_unless_failing(cx);
    }

    /// Closes Picture in Picture and releases what the view drew, because the
    /// block moved to another window.
    ///
    /// Call it before you drop the view.
    pub fn moved_away(&mut self, cx: &mut Context<Self>) {
        // Picture in Picture's layer is in the old window.
        self.close_picture_in_picture(cx);
        // Pictures drawn so far are in the old window's texture atlas, so the
        // old window releases them; the new one uploads its own copies.
        let block = self.block.read(cx);
        let player = block.player();
        let covers = [player.cover(), block.held_cover().cloned()];
        let covers = covers.into_iter().flatten().map(Picture::Image);
        for picture in player.frame().into_iter().chain(covers) {
            self.graveyard.bury(picture);
        }
        self.let_go_of_covers();
        for cue in std::mem::take(&mut self.cues).iter() {
            self.bury_cue(cue);
        }
    }

    /// Closes Picture in Picture, and moves all pictures that the block drew
    /// to the graveyard.
    ///
    /// Call it before you drop the block.
    pub fn release_pictures(&mut self, cx: &mut Context<Self>) {
        self.close_picture_in_picture(cx);
        let pictures = self.block.update(cx, |block, _| block.take_pictures());
        for picture in pictures {
            self.graveyard.bury(picture);
        }
        self.let_go_of_covers();
        for cue in std::mem::take(&mut self.cues).iter() {
            self.bury_cue(cue);
        }
    }

    /// Close Picture in Picture, if it's open or opening.
    pub(super) fn close_picture_in_picture(&mut self, cx: &mut Context<Self>) {
        if self.pip.take().is_some() {
            self.tell_picture_in_picture(cx);
        }
    }

    /// Tell its block where Picture in Picture is now.
    pub(super) fn tell_picture_in_picture(&mut self, cx: &mut Context<Self>) {
        let now = match &self.pip {
            None => PictureInPicture::Closed,
            Some(session) if session.started => PictureInPicture::Open,
            Some(_) => PictureInPicture::Opening,
        };
        self.block
            .update(cx, |block, cx| block.set_picture_in_picture(now, cx));
    }

    fn on_surface_click(&mut self, event: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.picture_clicked(event.click_count(), cx);
    }

    /// The picture was clicked, for the `clicks`th time in a row.
    pub(super) fn picture_clicked(&mut self, clicks: usize, cx: &mut Context<Self>) {
        // A single click makes the block the one shortcuts go to (on mouse
        // down) and puts the mouse to rest once no second click follows,
        // unless that brought it or its window in front; a double click
        // expands it.
        match clicks {
            1 => cx.emit(BlockViewEvent::PictureClicked {
                to_front: self.pressed_to_front,
            }),
            2 => self.send("block.zoom", serde_json::Value::Null, cx),
            _ => {}
        }
    }

    /// Returns `true` if the mouse is on the header or the controls. They then
    /// stay visible while the mouse rests.
    pub fn over_bars(&self) -> bool {
        self.header.hovered || self.controls.hovered
    }

    /// The panels `block` shows over its video: those it's set to, but
    /// none while its window shows video only.
    pub(super) fn over_video(&self, block: &Block) -> OverVideo {
        if self.layout.video_only {
            OverVideo::NONE
        } else {
            block.over_video()
        }
    }

    /// How far up `block` its subtitles keep clear of, for the controls
    /// while they show, and as they fade out with all over the video:
    /// none while they're hidden.
    pub(super) fn clearance(&self, block: &Block, cx: &App) -> Pixels {
        let live = block.player().info().is_some_and(|info| info.live);
        let shown = block.over_video().controls && self.overlays.at(ui::now(cx)) > 0.;
        controls_view::clearance(shown, live)
    }
}

/// Whether the header and controls show: always while pinned, otherwise
/// while the mouse is over the block, and not resting off them; and how
/// far in they are, fading as they show and hide.
pub(super) struct Reveal {
    pub(super) pinned: bool,
    pub(super) mouse_in_window: bool,
    /// From 0 (gone) to 1.
    pub(super) opacity: f32,
    /// They're drawn: while they're in at all, or may come in before the
    /// block is drawn again, with the mouse in the window and not resting
    /// off them, which moving it ends, laying the block out again
    /// (`BlockView::set_layout`); not once the window shows video only.
    pub(super) drawn: bool,
}

impl Reveal {
    /// `el`, a bar, as far in as they are.
    pub(super) fn apply(&self, el: Div) -> Div {
        el.opacity(self.opacity)
    }
}

impl Render for BlockView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.hooks.rendering();
        self.render_unless_failing(window, cx)
    }
}

impl BlockView {
    /// The block as it's drawn: what it plays, and the bars and panels
    /// over it.
    pub(super) fn render_block(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.hooks.drawing();
        self.take_tick(window, cx);
        self.controls.seek_picture.settle(&self.graveyard);
        self.note_see_through(cx);
        self.follow_cover(window, cx);
        self.controls.follow_loop(self.block.read(cx), cx);
        // Bars hidden aren't drawn, so the mouse isn't over them, and no
        // menu is open from them.
        let shown = self.over_video(self.block.read(cx));
        if !shown.top_bar {
            self.header.hovered = false;
        }
        if !shown.controls {
            self.controls.close(cx);
        }

        let entity = self.block.clone();
        let block = entity.read(cx);
        let theme = Theme::get(window, cx);
        let settings = cx.global::<Settings>();
        let cover = block.fills();
        let subtitle_style = settings.subtitles.clone();
        let player = block.player();
        let info = player.info();
        let framing = block.framing_for(info.as_deref());
        let has_video = player.frame().is_some();
        let casting = block.casts_picture();
        let pinned = self.pinned(block, cx);
        // A resting mouse counts as gone, unless it rests on the bars.
        let layout = self.layout;
        let mouse_in_window = layout.mouse_in_window && (!layout.mouse_idle || self.over_bars());
        let hide_pointer = self.hides_pointer(block, cx);
        // One that has started and then stalls, as it plays; opening has
        // its own message. Paused, stepping a frame say, nothing waits.
        let stalled = !casting
            && player.is_playing()
            && player.is_stalled()
            && (has_video || info.as_ref().is_some_and(|i| !i.has_video));
        let (reveal, overlays) = self.fade(pinned, mouse_in_window, window, cx);

        let bars = self.render_bars(block, &reveal, info.as_deref(), &theme, window, cx);
        let osd = self.render_osd(block, overlays, window, cx);
        let console = self.render_console(block, &theme, cx);
        let lower_right = self.render_lower_right(block, overlays, &theme, cx);

        let surface = self.render_surface(block, window, cx);

        div()
            .id("player")
            .when(hide_pointer, |this| this.cursor(CursorStyle::None))
            .relative()
            .size_full()
            .overflow_hidden()
            .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, window, cx| {
                // Where it activates the window, macOS says so (`first_mouse`);
                // elsewhere the window may not be active yet.
                this.pressed_to_front =
                    !this.layout.active || event.first_mouse || !window.is_window_active();
                if !this.layout.active {
                    cx.emit(BlockViewEvent::Activate);
                }
                cx.emit(BlockViewEvent::Pressed);
            }))
            // Shortcuts go to the block the mouse is over, as its controls
            // show there, unless Settings have them go to the one clicked;
            // not while it drags something of another block's, nor where
            // another opened in front as the mouse rested on it, till it's
            // left it and come back.
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                let follows = cx.global::<Settings>().block_focus == BlockFocus::UnderMouse;
                let brings = !this.layout.active && !this.stays_behind;
                if follows && brings && event.pressed_button.is_none() {
                    cx.emit(BlockViewEvent::Activate);
                }
            }))
            .child(watch_hover(self.hovered, cx))
            .child(watch_swipes(cx))
            .child(watch_pinches(block, cx))
            // Black around a picture, but nothing at all around one that
            // shows what's behind the window, so that all of it does.
            .when(!self.see_through, |this| {
                this.bg(
                    if !casting && (has_video || info.as_ref().is_some_and(|i| i.has_video)) {
                        black()
                    } else {
                        theme.block
                    },
                )
            })
            .child(surface.child(match self.render_cast(block, &theme, cx) {
                Some(cast) => cast,
                None => self.render_content(block, &theme, framing, cover, cx),
            }))
            // Over the picture, under the rest.
            .children((self.moves_picture(block)).then(|| hold_picture(self.hold, cx)))
            .children(self.window_strip(reveal.drawn && shown.top_bar, window, cx))
            // In Picture in Picture, the subtitles are in its window.
            .when(
                !self.cues.is_empty() && !self.in_picture_in_picture() && !casting,
                |this| {
                    this.child(self.render_subtitles(
                        &reveal,
                        framing,
                        cover,
                        self.clearance(block, cx),
                        &theme,
                        subtitle_style,
                    ))
                },
            )
            .when(stalled, |this| this.child(render_buffering()))
            .children(lower_right)
            .children(console)
            .children(osd)
            .children(bars)
            .when(layout.focus_ring, |this| {
                this.child(render_focus_ring(theme.accent))
            })
    }

    /// The bars fading in and out as they show and hide, `pinned` or with
    /// the mouse over the block, and with them all over the video as its
    /// window shows video only: how they show, and how far in all over the
    /// video is. It asks for the next frame while either fades.
    fn fade(
        &mut self,
        pinned: bool,
        mouse_in_window: bool,
        window: &Window,
        cx: &App,
    ) -> (Reveal, f32) {
        let (now, fades) = (ui::now(cx), Fades::get(cx));
        self.overlays.show(!self.layout.video_only, now, fades);
        self.bars
            .show(pinned || (mouse_in_window && self.hovered), now, fades);
        if self.overlays.is_fading(now) || self.bars.is_fading(now) {
            window.request_animation_frame();
        }
        let overlays = self.overlays.at(now);
        let opacity = self.bars.at(now) * overlays;
        let reveal = Reveal {
            pinned,
            mouse_in_window,
            opacity,
            drawn: overlays > 0. && (opacity > 0. || mouse_in_window),
        };
        (reveal, overlays)
    }

    /// The header and the controls, those Settings has shown over the
    /// video: one hidden isn't drawn, nor are they while they're gone, each
    /// frame it plays; nor is the mouse on them meanwhile. Fading out as
    /// the window shows video only, they're as they were.
    fn render_bars(
        &mut self,
        block: &Block,
        reveal: &Reveal,
        info: Option<&MediaInfo>,
        theme: &Theme,
        window: &Window,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        if !reveal.drawn {
            self.header.hovered = false;
            self.controls.hovered = false;
            return Vec::new();
        }
        let shown = block.over_video();
        let header = shown
            .top_bar
            .then(|| BlockHeaderView::render(self, block, reveal, info, window, cx));
        let controls = shown.controls.then(|| {
            let (asked, graveyard) = (&self.block, &self.graveyard);
            (self.controls).render(block, asked, reveal, info, theme, graveyard, window, cx)
        });
        // Presses on the bars mustn't reach the surface underneath (which
        // expands the block and drags it), but they can't `occlude()`
        // either: an occluding child stops its parent counting as hovered,
        // which would hide the bars as soon as the pointer moved onto them.
        let header = header.map(|header| {
            let hovered = cx.listener(|this, hovered: &bool, _, cx| {
                this.header.hovered = *hovered;
                cx.notify();
            });
            self.drag_by_header(header.id("header").on_hover(hovered), block, window, cx)
                .into_any_element()
        });
        let controls = controls.map(|controls| {
            let controls = controls
                .id("controls")
                .debug_selector(|| "controls-panel".into())
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    this.controls.hovered = *hovered;
                    // Ready to play, or seek, from the frame shown.
                    if *hovered {
                        this.block.update(cx, |block, _| block.warm());
                    }
                    cx.notify();
                }))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
            controls_view::at_the_bottom(controls).into_any_element()
        });
        header.into_iter().chain(controls).collect()
    }

    /// Take what playback has for this frame: retire the picture it drew
    /// over, show the cues now, follow the sound's level, let a note that's
    /// been shown long enough go, and ask for the next frame while anything
    /// moves.
    fn take_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (tick, drawn, cues, level, held) = self.update_block(cx, |block, cx| {
            let tick = block.tick(cx);
            let held = block.let_go_of_held();
            block.let_go_of_shown_note(ui::now(cx));
            let player = block.player();
            let drawn = player.frame().map(|frame| frame.id());
            (tick, drawn, player.subtitles(), player.level(), held)
        });
        if let Some(picture) = tick.retired {
            self.retire(picture);
        }
        if let Some(cover) = held {
            self.graveyard.bury(Picture::Image(cover));
        }
        self.drawn = drawn;
        self.show_cues(cues);
        self.level = if level > self.level {
            level
        } else {
            self.level * LEVEL_FALLOFF + level * (1. - LEVEL_FALLOFF)
        };
        if self.shows_sound(cx) && cx.global::<Settings>().music_mode.visualizer == Visualizer::Wave
        {
            let player = self.block.read(cx).player();
            self.wave.follow(player);
        }
        if tick.animate || self.level > 0.005 || self.wave.moves() {
            window.request_animation_frame();
        }
    }

    /// Whether it shows a sound file, or one with only a cover.
    fn shows_sound(&self, cx: &App) -> bool {
        let info = self.block.read(cx).shown_info();
        info.is_some_and(|(info, _)| !info.has_video)
    }

    /// Show the cover of the sound file it plays, turning over into it from
    /// the one before; and as it turns, fade from that one's blur to the
    /// blur of this one, where Music Mode says to fill the block with it,
    /// and from its colors to this one's, for a visualizer to glow in. What
    /// shows stays till it's known whether the file has a cover; with no
    /// sound file, it all goes. It asks for the next frame while any of it
    /// moves.
    fn follow_cover(&mut self, window: &Window, cx: &App) {
        if !self.shows_sound(cx) {
            self.let_go_of_covers();
            return;
        }
        let mode = cx.global::<Settings>().music_mode;
        if mode.visualizer == Visualizer::None {
            self.cover_colors.clear();
        }
        let mut gone = Vec::new();
        if !mode.cover_background {
            gone.extend(self.cover_background.take());
        }
        let (now, over) = (ui::now(cx), ui::motion::duration(COVER_TURN, cx));
        let block = self.block.read(cx);
        let cover = block.cover();
        if cover.is_some() || block.player().cover_known() {
            if mode.visualizer != Visualizer::None {
                self.cover_colors.follow(cover.as_deref(), now, over);
            }
            if mode.cover_background {
                gone.extend((self.cover_background).follow(cover.as_deref(), now, over));
            }
            gone.extend(self.cover_turn.follow(cover, now, over));
        }
        for gone in gone {
            self.graveyard.bury(Picture::Image(gone));
        }
        // The block has let go of the one it turns over from.
        for drawn in self.cover_turn.pictures() {
            self.graveyard.unbury(drawn.id);
        }
        if self.cover_turn.turning(now)
            || self.cover_colors.fading(now)
            || self.cover_background.fading(now)
        {
            window.request_animation_frame();
        }
    }

    /// Show no cover, nor its blur or its colors, and let go of what it drew
    /// of them.
    fn let_go_of_covers(&mut self) {
        self.cover_colors.clear();
        let covers = self.cover_turn.take();
        for gone in covers.into_iter().chain(self.cover_background.take()) {
            self.graveyard.bury(Picture::Image(gone));
        }
    }

    /// Returns `true` if the transparent parts of the video show what is
    /// behind the window.
    ///
    /// This depends on Settings, and the window must then be transparent too.
    pub fn see_through(&self) -> bool {
        self.see_through
    }

    /// Tell its window when it starts or stops showing what's behind it
    /// where its video is see-through.
    fn note_see_through(&mut self, cx: &mut Context<Self>) {
        let block = self.block.read(cx);
        let player = block.player();
        let see_through = cx.global::<Settings>().transparency == Transparency::SeeThrough
            && player.error().is_none()
            && player.frame().is_some()
            && player.info().is_some_and(|info| info.alpha)
            && !block.casts_picture()
            && !self.in_picture_in_picture();
        if see_through != self.see_through {
            self.see_through = see_through;
            cx.emit(BlockViewEvent::SeeThrough);
        }
    }

    /// Whether the header and controls show wherever the mouse is: as they
    /// are `kept`, or while its window is being resized. Otherwise they
    /// follow the mouse, playing or not.
    fn pinned(&self, block: &Block, cx: &App) -> bool {
        self.kept(block, cx) || self.layout.resizing
    }

    /// Whether the header and controls are there for the mouse to use,
    /// wherever it is: always, as Settings says, or while something on them
    /// is in use, or it has gone wrong.
    fn kept(&self, block: &Block, cx: &App) -> bool {
        cx.global::<Settings>().controls == ControlsVisibility::Always
            || self.controls.in_use(cx)
            || block.player().error().is_some()
    }

    /// Whether the pointer hides over the block: the mouse rests in the
    /// window, off the bars, as they aren't `kept`, until it moves. The
    /// bars that show as the window is resized don't bring it back: going
    /// to full screen, it would flicker.
    fn hides_pointer(&self, block: &Block, cx: &App) -> bool {
        let layout = self.layout;
        layout.mouse_in_window && layout.mouse_idle && !self.over_bars() && !self.kept(block, cx)
    }

    /// What the picture shows on, filling the block: a double click on it
    /// expands the block, and dragging it drags the block.
    fn render_surface(&self, block: &Block, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let surface = div()
            .id("surface")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .on_click(cx.listener(Self::on_surface_click));
        self.drag_by_picture(surface, block, window, cx)
    }

    /// The cues showing, placed on the picture and kept above the controls
    /// while they show, `controls_height` up the block.
    fn render_subtitles(
        &self,
        reveal: &Reveal,
        framing: Option<Framing>,
        cover: bool,
        controls_height: Pixels,
        theme: &Theme,
        style: SubtitleStyle,
    ) -> impl IntoElement {
        subtitles::render::overlay(
            self.cues.clone(),
            subtitles::render::Layout {
                framing: framing
                    .map(|framing| Box::new(framing) as Box<dyn subtitles::render::Framing>),
                cover,
                controls_height,
                controls_pinned: reveal.pinned,
                mouse_in_window: reveal.mouse_in_window,
                font: theme.font.clone(),
                style,
            },
        )
    }
}

/// Keeps the view's `hovered` as the mouse is over the block, however it
/// came to be or stopped being: over it as it moves, as the block is laid
/// out again under it, and as a menu's backdrop comes over it or goes, as
/// each frame is drawn. Under all the block draws, it fills it.
fn watch_hover(hovered: bool, cx: &Context<BlockView>) -> impl IntoElement {
    let view = cx.entity().downgrade();
    let set = move |now: bool, cx: &mut App| {
        view.update(cx, |view, cx| {
            if view.hovered != now {
                view.hovered = now;
                view.stays_behind &= now;
                cx.notify();
            }
        })
        .ok();
    };
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, cx| {
            if hitbox.is_hovered(window) != hovered {
                let set = set.clone();
                let now = hitbox.is_hovered(window);
                cx.defer(move |cx| set(now, cx));
            }
            window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && hitbox.is_hovered(window) != hovered {
                    set(hitbox.is_hovered(window), cx);
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// A ring round the block the keys went to, over everything in it.
fn render_focus_ring(color: Hsla) -> Div {
    div()
        .debug_selector(|| "focus-ring".into())
        .absolute()
        .inset_0()
        .border_2()
        .border_color(color)
}

/// Says it waits for data, in the middle of the block.
fn render_buffering() -> Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .child(Panel::note("Buffering…").text_xs())
        .debug_selector(|| "buffering".into())
}

/// The hooks a block view calls: none, but in a test.
#[cfg(not(test))]
type Hooked = Unhooked;
#[cfg(test)]
use hooks::Hooked;

impl Hooks for Unhooked {}

/// What a block view tells a test, and asks of it.
pub(super) trait Hooks {
    /// The picture or the header moved the window.
    fn moved_window(&mut self) {}

    /// It's rendered.
    fn rendering(&mut self) {}

    /// It's to be drawn.
    fn drawing(&self) {}
}

#[cfg(test)]
#[path = "tests/block_view_hooks.rs"]
pub(crate) mod hooks;

#[cfg(test)]
#[path = "tests/block_view.rs"]
mod tests;
