//! The view of a preview: the picture or the cover, and the controls.

use std::cell::{Cell, OnceCell, RefCell};
use std::time::Instant;

use gpui::{Background, Bounds, HostedVideo, Pixels, Upscaling, Video, black, point, px, size};
use media::sphere::Facing;
use media::zoom::Zoom;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, Sel};
use objc2::{
    AnyThread, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    sel,
};
use objc2_app_kit::{
    NSAccessibility, NSAnimatablePropertyContainer, NSAppearance, NSAppearanceCustomization,
    NSAppearanceNameDarkAqua, NSAppearanceNameVibrantDark, NSButton, NSColor, NSEvent, NSFont,
    NSFontWeightMedium, NSFontWeightRegular, NSImage, NSImageScaling, NSImageSymbolConfiguration,
    NSImageSymbolScale, NSImageView, NSLineBreakMode, NSSlider, NSTextAlignment, NSTextField,
    NSTrackingArea, NSTrackingAreaOptions, NSView,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSData, NSRect, NSString};

use crate::controls::{Fade, Pointer};
use crate::layout::{self, Bar, Places};
use crate::menus::Menu;
use crate::overlay::{Cues, Overlay};
use crate::panel::Panel;
use crate::preview::{Content, Preview, Shown, Track};
use crate::volume;

/// What the button and the slider of the volume are for.
const VOLUME: &str = "Volume";
/// The heading over the reason that a file cannot play, as in the app.
const CANT_PLAY: &str = "Can't play this file";
/// The symbol for a sound without a cover.
const NO_COVER: &str = "music.note";
/// The roundness of the badge.
const BADGE_CORNER: f64 = 6.0;
/// The size of the symbols in the bar and of its texts, as in the bar of macOS.
const SYMBOL_POINTS: f64 = 13.0;
const TIME_POINTS: f64 = 12.0;
/// The symbols of the buttons that skip back and forward, the names of macOS 26
/// first, and what they do.
const SKIPS: [(&[&str], &str); 2] = [
    (
        &["15.arrow.trianglehead.counterclockwise", "gobackward.15"],
        "Skip Back 15 Seconds",
    ),
    (
        &["15.arrow.trianglehead.clockwise", "goforward.15"],
        "Skip Forward 15 Seconds",
    ),
];

/// The methods of the controller that the controls call.
pub struct Actions {
    /// Plays or pauses.
    pub toggle: Sel,
    /// Skip back and forward.
    pub skips: [Sel; 2],
    /// Moves to the position of the slider.
    pub move_to: Sel,
    /// Opens the menu of a button. The tag of the button is the place of its
    /// menu in [`Menu::ALL`].
    pub open_menu: Sel,
    /// Opens or closes the panel with the volume.
    pub toggle_volume: Sel,
    /// Sets the volume of the slider in that panel.
    pub set_volume: Sel,
}

/// The parts of a preview's view, from the back to the front.
pub struct Parts {
    /// The picture, or none without a GPU.
    video: RefCell<Option<HostedVideo>>,
    subtitles: RefCell<Overlay>,
    cover: Retained<NSImageView>,
    title: Retained<NSTextField>,
    /// Under the title.
    lines: [Retained<NSTextField>; 2],
    controls: Panel,
    play: Retained<NSButton>,
    /// Back and forward.
    skips: [Retained<NSButton>; 2],
    slider: Retained<NSSlider>,
    /// The position and the length.
    times: [Retained<NSTextField>; 2],
    /// Opens the panel with the volume.
    volume: Retained<NSButton>,
    /// The buttons of [`Menu::ALL`].
    menus: [Retained<NSButton>; 3],
    volume_panel: Panel,
    volume_slider: Retained<NSSlider>,
    badge: Panel,
    badge_text: Retained<NSTextField>,
}

/// What the view holds.
pub struct Ivars {
    parts: OnceCell<Parts>,
    content: RefCell<Content>,
    /// The buttons at the right end of the bar.
    buttons: RefCell<Buttons>,
    /// The volume that its button shows.
    shown_volume: Cell<Option<f32>>,
    /// The text on the badge.
    badge: RefCell<Option<String>>,
    fade: Cell<Fade>,
    /// Whether the play button says pause.
    says_pause: Cell<Option<bool>>,
    /// Whether the controls are faded in.
    faded_in: Cell<bool>,
}

/// What has a button at the right end of the bar, from the left to the right.
#[derive(Clone, Debug, Default, PartialEq)]
struct Buttons {
    has_volume: bool,
    menus: Vec<Menu>,
}

define_class!(
    /// The view that Quick Look shows.
    // SAFETY: NSView's methods below may all be overridden, and the view has
    // no `Drop`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "PlaysPreviewView"]
    #[ivars = Ivars]
    pub struct PreviewView;

    unsafe impl NSObjectProtocol for PreviewView {}

    impl PreviewView {
        /// Counts from the top left corner, as the layout does.
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(layout))]
        fn layout(&self) {
            // SAFETY: NSView's own.
            let _: () = unsafe { msg_send![super(self), layout] };
            self.arrange();
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, event: &NSEvent) {
            self.pointer_moved(event);
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            self.pointer_moved(event);
        }

        /// Closes the panel with the volume, unless the click is in it.
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            if !self.is_over(&self.parts().volume_panel, event) {
                self.change_fade(Fade::close_volume);
                self.show_volume(Instant::now());
            }
            // SAFETY: NSView's own.
            let _: () = unsafe { msg_send![super(self), mouseDown: event] };
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            self.change_fade(Fade::pointer_left);
        }
    }
);

impl PreviewView {
    /// Creates the view with nothing in it. `target` gets the `actions` when the
    /// user operates the controls.
    pub fn new(
        frame: NSRect,
        target: &AnyObject,
        actions: &Actions,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars {
            parts: OnceCell::new(),
            content: RefCell::new(Content::Opening),
            buttons: RefCell::default(),
            shown_volume: Cell::new(None),
            badge: RefCell::default(),
            fade: Cell::new(Fade::new(Instant::now())),
            says_pause: Cell::new(None),
            faded_in: Cell::new(true),
        });
        // SAFETY: NSView's own initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        this.setWantsLayer(true);
        let parts = Parts::new(target, actions, mtm);
        if let Some(video) = parts.video.borrow().as_ref() {
            this.addSubview(&video_view(video));
        }
        this.addSubview(&parts.cover);
        this.addSubview(&parts.title);
        for line in &parts.lines {
            this.addSubview(line);
        }
        this.addSubview(parts.badge.view());
        this.addSubview(parts.controls.view());
        this.addSubview(parts.volume_panel.view());
        let _ = this.ivars().parts.set(parts);
        this.follow_pointer();
        this.show_content(&Content::Opening);
        this
    }

    fn parts(&self) -> &Parts {
        self.ivars().parts.get().expect("set as the view is made")
    }

    /// Shows the state of `preview` at `now`.
    pub fn update(&self, preview: &Preview, now: Instant) {
        let content = preview.content();
        if *self.ivars().content.borrow() != content {
            self.show_content(&content);
        }
        self.show_buttons(Buttons {
            has_volume: preview.has_sound(),
            menus: preview.menus(),
        });
        self.show_badge(preview.badge());
        let playing = preview.is_playing();
        self.update_controls(preview, playing);
        let is_shown = match content {
            Content::Video(..) => self.ivars().fade.get().is_shown(playing, now),
            Content::Opening | Content::Sound(_) | Content::Failed(_) => true,
        };
        if self.ivars().faded_in.replace(is_shown) != is_shown {
            let alpha = if is_shown { 1.0 } else { 0.0 };
            for panel in [&self.parts().controls, &self.parts().badge] {
                panel.view().animator().setAlphaValue(alpha);
            }
        }
        self.show_volume(now);
        if let Some(shown) = preview.shown() {
            self.show_picture(&shown, preview, is_shown);
        }
    }

    /// Keeps the controls on screen while one of their menus is open.
    pub fn menu_opened(&self) {
        self.change_fade(Fade::menu_opened);
    }

    /// Reports that the menu closed.
    pub fn menu_closed(&self, now: Instant) {
        self.change_fade(|fade| fade.menu_closed(now));
    }

    /// Takes the picture away, as its player ends.
    pub fn clear(&self) {
        if let Some(video) = self.parts().video.borrow_mut().as_mut() {
            video.clear();
        }
        self.parts().subtitles.borrow_mut().clear();
        self.change_fade(Fade::close_volume);
        self.show_volume(Instant::now());
    }

    /// Opens the panel with the volume at `now`, or closes it.
    pub fn toggle_volume(&self, now: Instant) {
        self.change_fade(|fade| fade.toggle_volume(now));
        self.show_volume(now);
    }

    /// Reports that the user changed the volume at `now`.
    pub fn volume_changed(&self, now: Instant) {
        self.change_fade(|fade| fade.volume_changed(now));
    }

    /// Shows or hides the panel with the volume, as it is at `now`.
    fn show_volume(&self, now: Instant) {
        let is_shown = self.ivars().fade.get().is_volume_shown(now);
        self.parts().volume_panel.view().setHidden(!is_shown);
    }

    fn change_fade(&self, change: impl FnOnce(&mut Fade)) {
        let mut fade = self.ivars().fade.get();
        change(&mut fade);
        self.ivars().fade.set(fade);
    }

    /// Shows `buttons`, and hides the others.
    fn show_buttons(&self, buttons: Buttons) {
        if *self.ivars().buttons.borrow() == buttons {
            return;
        }
        let parts = self.parts();
        parts.volume.setHidden(!buttons.has_volume);
        for (menu, button) in Menu::ALL.iter().zip(&parts.menus) {
            button.setHidden(!buttons.menus.contains(menu));
        }
        self.ivars().buttons.replace(buttons);
        self.arrange();
    }

    /// Shows the badge with `text`, or no badge.
    fn show_badge(&self, text: Option<String>) {
        if *self.ivars().badge.borrow() == text {
            return;
        }
        let parts = self.parts();
        parts.badge.view().setHidden(text.is_none());
        set_text(&parts.badge_text, text.as_deref());
        self.ivars().badge.replace(text);
        self.arrange();
    }

    /// Shows the parts for `content`, and hides the others.
    fn show_content(&self, content: &Content) {
        self.ivars().content.replace(content.clone());
        let parts = self.parts();
        let (title, lines) = match content {
            Content::Opening | Content::Video(..) => (None, Vec::new()),
            Content::Sound(track) => (Some(track.title.as_str()), track.details()),
            Content::Failed(reason) => (Some(CANT_PLAY), vec![reason.as_str()]),
        };
        set_text(&parts.title, title);
        for (at, line) in parts.lines.iter().enumerate() {
            set_text(line, lines.get(at).copied());
        }
        let track = match content {
            Content::Sound(track) => Some(track),
            _ => None,
        };
        parts.cover.setHidden(track.is_none());
        if let Some(track) = track {
            parts.cover.setImage(cover(track).as_deref());
        }
        let plays = matches!(content, Content::Video(..) | Content::Sound(_));
        parts.controls.view().setHidden(!plays);
        // Over a picture, the controls are dark in the light appearance too.
        let is_dark = matches!(content, Content::Video(..));
        // SAFETY: the name is a constant of AppKit.
        let dark = is_dark.then_some(unsafe { NSAppearanceNameVibrantDark });
        let appearance = dark.and_then(NSAppearance::appearanceNamed);
        for panel in [&parts.controls, &parts.volume_panel] {
            panel.set_appearance(appearance.as_deref());
        }
        // SAFETY: as above.
        let dark = is_dark.then_some(unsafe { NSAppearanceNameDarkAqua });
        let appearance = dark.and_then(NSAppearance::appearanceNamed);
        let fill = match is_dark {
            true => NSColor::whiteColor(),
            false => NSColor::labelColor(),
        };
        for slider in [&parts.slider, &parts.volume_slider] {
            // The other appearance makes the white of the slider see-through.
            slider.setAppearance(appearance.as_deref());
            slider.setTrackFillColor(Some(&fill));
        }
        self.arrange();
    }

    /// Puts every part in its place.
    fn arrange(&self) {
        let Some(parts) = self.ivars().parts.get() else {
            return;
        };
        let bounds = self.bounds();
        let places = Places::new(&self.ivars().content.borrow(), bounds.size);
        if let Some(video) = parts.video.borrow().as_ref() {
            video_view(video).setFrame(bounds);
        }
        parts.cover.setFrame(places.cover);
        parts.title.setFrame(places.title);
        for (line, place) in parts.lines.iter().zip(places.lines) {
            line.setFrame(place);
        }
        self.arrange_controls(parts, places.controls);
        let text = parts.badge_text.sizeThatFits(bounds.size);
        let badge = layout::badge(text);
        parts.badge.arrange(badge, Some(BADGE_CORNER));
        (parts.badge_text).setFrame(layout::badge_text(badge.size, text));
    }

    /// Puts the controls into the bar at `place`, and the panel with the volume
    /// over its button.
    fn arrange_controls(&self, parts: &Parts, place: CGRect) {
        parts.controls.arrange(place, None);
        let buttons = self.ivars().buttons.borrow();
        let widths = (parts.times.iter()).map(|time| time.sizeThatFits(place.size).width.ceil());
        let count = usize::from(buttons.has_volume) + buttons.menus.len();
        let bar = Bar::new(place.size, widths.fold(0.0, f64::max), count);
        parts.play.setFrame(bar.play);
        parts.slider.setFrame(bar.slider);
        place_or_hide(&parts.skips, bar.skips);
        place_or_hide(&parts.times, bar.times);
        let mut places = bar.buttons.into_iter();
        if let Some(button) = buttons.has_volume.then(|| places.next()).flatten() {
            parts.volume.setFrame(button);
            let on_view = CGPoint::new(place.origin.x + button.origin.x, place.origin.y);
            let panel = layout::volume(place, CGRect::new(on_view, button.size));
            parts.volume_panel.arrange(panel, None);
            (parts.volume_slider).setFrame(layout::volume_slider(panel.size));
        }
        let menus = Menu::ALL.iter().zip(&parts.menus);
        let shown = menus.filter(|(menu, _)| buttons.menus.contains(menu));
        for ((_, button), place) in shown.zip(places) {
            button.setFrame(place);
        }
    }

    /// Draws the picture, and the ones after it when they are due, with the
    /// subtitles over it. `has_controls` says whether the controls show.
    fn show_picture(&self, shown: &Shown, preview: &Preview, has_controls: bool) {
        let mut video = self.parts().video.borrow_mut();
        let Some(video) = video.as_mut() else {
            return;
        };
        let view = self.bounds().size;
        let bounds: Bounds<Pixels> = Bounds::new(
            point(px(0.), px(0.)),
            size(px(view.width as f32), px(view.height as f32)),
        );
        let picture = shown.framing.fit(bounds, false);
        let area = (picture.size.width.into(), picture.size.height.into());
        let cues = Cues {
            cues: preview.subtitles(),
            fonts: preview.fonts(),
            picture: rect(picture),
            framing: shown.framing,
            controls_top: has_controls.then(|| self.parts().controls.view().frame().origin.y),
        };
        let mut subtitles = self.parts().subtitles.borrow_mut();
        subtitles.show(&cues, self, &video_view(video));
        let (image_buffer, look) = shown.feed.for_drawing(&shown.frame, shown.look);
        video.show(
            picture,
            image_buffer,
            look,
            // 360° video shows its front.
            (shown.framing).seen(Facing::default(), &Zoom::default(), area),
            Upscaling::Smooth,
            Video {
                feed: shown.feed.clone(),
                under: Some(Background::from(black())),
            },
        );
    }

    fn update_controls(&self, preview: &Preview, playing: bool) {
        let parts = self.parts();
        if self.ivars().says_pause.replace(Some(playing)) != Some(playing) {
            let (symbol, says) = if playing {
                ("pause.fill", "Pause")
            } else {
                ("play.fill", "Play")
            };
            parts.play.setImage(control(&[symbol], says).as_deref());
        }
        let duration = preview.duration();
        for skip in &parts.skips {
            skip.setEnabled(duration.is_some());
        }
        parts.slider.setEnabled(duration.is_some());
        parts.slider.setMaxValue(duration.unwrap_or(1.0));
        parts.slider.setDoubleValue(preview.position());
        let mut has_new_size = false;
        for (label, time) in parts.times.iter().zip(preview.times()) {
            let (before, time) = (label.stringValue(), NSString::from_str(&time));
            if !before.isEqualToString(&time) {
                label.setStringValue(&time);
                // All digits have the same width.
                has_new_size |= before.length() != time.length();
            }
        }
        if has_new_size {
            self.arrange();
        }
        let volume = preview.volume();
        parts.volume_slider.setDoubleValue(volume.into());
        if self.ivars().shown_volume.replace(Some(volume)) != Some(volume) {
            parts.volume.setImage(speaker(volume).as_deref());
        }
    }

    /// Has AppKit report the pointer over the view, in any window.
    fn follow_pointer(&self) {
        let options = NSTrackingAreaOptions::MouseEnteredAndExited
            | NSTrackingAreaOptions::MouseMoved
            | NSTrackingAreaOptions::ActiveAlways
            | NSTrackingAreaOptions::InVisibleRect;
        // SAFETY: the owner is a view with the methods AppKit calls.
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                self.bounds(),
                options,
                Some(self),
                None,
            )
        };
        self.addTrackingArea(&area);
    }

    /// Whether the pointer is over `panel`, which shows.
    fn is_over(&self, panel: &Panel, event: &NSEvent) -> bool {
        let at = self.convertPoint_fromView(event.locationInWindow(), None);
        let view = panel.view();
        !view.isHidden() && self.mouse_inRect(at, view.frame())
    }

    fn pointer_moved(&self, event: &NSEvent) {
        let parts = self.parts();
        let controls = [&parts.controls, &parts.volume_panel];
        let pointer = if controls.iter().any(|panel| self.is_over(panel, event)) {
            Pointer::Controls
        } else {
            Pointer::Elsewhere
        };
        self.change_fade(|fade| fade.pointer_moved(pointer, Instant::now()));
    }
}

impl Parts {
    fn new(target: &AnyObject, actions: &Actions, mtm: MainThreadMarker) -> Self {
        let cover = NSImageView::new(mtm);
        cover.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
        cover.setContentTintColor(Some(&NSColor::tertiaryLabelColor()));
        let title = label(&NSFont::boldSystemFontOfSize(15.0), mtm);
        let lines = [(); 2].map(|()| {
            let line = label(&NSFont::systemFontOfSize(13.0), mtm);
            line.setTextColor(Some(&NSColor::secondaryLabelColor()));
            // A reason has room for more than one line.
            line.setLineBreakMode(NSLineBreakMode::ByWordWrapping);
            line.setMaximumNumberOfLines(3);
            if let Some(cell) = line.cell() {
                cell.setTruncatesLastVisibleLine(true);
            }
            line
        });

        let controls = Panel::glass(mtm);
        let play = button(target, actions.toggle, mtm);
        controls.add(&play);
        let mut skips = SKIPS.iter().zip(actions.skips);
        let skips = [(); 2].map(|()| {
            let ((symbols, says), action) = skips.next().expect("two");
            let button = button(target, action, mtm);
            button.setImage(control(symbols, says).as_deref());
            button.setToolTip(Some(&NSString::from_str(says)));
            controls.add(&button);
            button
        });
        let slider = slider("Position", target, actions.move_to, mtm);
        controls.add(&slider);
        // SAFETY: the weight is a constant of AppKit.
        let weight = unsafe { NSFontWeightRegular };
        let font = NSFont::monospacedDigitSystemFontOfSize_weight(TIME_POINTS, weight);
        let times = [NSTextAlignment::Left, NSTextAlignment::Right].map(|alignment| {
            let time = label(&font, mtm);
            time.setAlignment(alignment);
            time.setTextColor(Some(&NSColor::secondaryLabelColor()));
            controls.add(&time);
            time
        });
        let volume = button(target, actions.toggle_volume, mtm);
        volume.setToolTip(Some(&NSString::from_str(VOLUME)));
        volume.setHidden(true);
        controls.add(&volume);
        let mut tag = 0;
        let menus = Menu::ALL.map(|menu| {
            let button = button(target, actions.open_menu, mtm);
            button.setImage(control(menu.symbols(), menu.name()).as_deref());
            button.setToolTip(Some(&NSString::from_str(menu.name())));
            button.setTag(tag);
            tag += 1;
            button.setHidden(true);
            controls.add(&button);
            button
        });
        let volume_panel = Panel::glass(mtm);
        volume_panel.view().setHidden(true);
        let volume_slider = self::slider(VOLUME, target, actions.set_volume, mtm);
        volume_slider.setVertical(true);
        volume_panel.add(&volume_slider);
        let badge = Panel::blur(mtm);
        badge.view().setHidden(true);
        // The badge is always over a picture.
        // SAFETY: the name is a constant of AppKit.
        let dark = NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua });
        badge.set_appearance(dark.as_deref());
        let badge_text = label(&NSFont::boldSystemFontOfSize(11.0), mtm);
        badge.add(&badge_text);
        Self {
            video: RefCell::new(HostedVideo::new()),
            subtitles: RefCell::default(),
            cover,
            title,
            lines,
            controls,
            play,
            skips,
            slider,
            times,
            volume,
            menus,
            volume_panel,
            volume_slider,
            badge,
            badge_text,
        }
    }
}

/// Puts the `parts` at their `places`, or hides them if they have none.
fn place_or_hide<T: AsRef<NSView>>(parts: &[Retained<T>; 2], places: Option<[CGRect; 2]>) {
    for (at, part) in parts.iter().enumerate() {
        let part: &NSView = (**part).as_ref();
        part.setHidden(places.is_none());
        if let Some(places) = places {
            part.setFrame(places[at]);
        }
    }
}

/// A slider from 0 to 1, which `says` describes for VoiceOver. `target` gets
/// `action` each time it moves.
fn slider(
    says: &str,
    target: &AnyObject,
    action: Sel,
    mtm: MainThreadMarker,
) -> Retained<NSSlider> {
    let slider = NSSlider::new(mtm);
    slider.setContinuous(true);
    slider.setAccessibilityLabel(Some(&NSString::from_str(says)));
    // SAFETY: as for the buttons.
    unsafe {
        slider.setTarget(Some(target));
        slider.setAction(Some(action));
    }
    slider
}

/// A button with a symbol. `target` gets `action` when the user presses it.
fn button(target: &AnyObject, action: Sel, mtm: MainThreadMarker) -> Retained<NSButton> {
    let button = NSButton::new(mtm);
    button.setTitle(&NSString::new());
    button.setBordered(false);
    button.setContentTintColor(Some(&NSColor::labelColor()));
    // SAFETY: the target is the controller, which has the method, and which
    // holds the view for as long as it is there.
    unsafe {
        button.setTarget(Some(target));
        button.setAction(Some(action));
    }
    button
}

/// `bounds` as AppKit has it.
fn rect(bounds: Bounds<Pixels>) -> CGRect {
    let (origin, size) = (bounds.origin, bounds.size);
    CGRect::new(
        CGPoint::new(f32::from(origin.x).into(), f32::from(origin.y).into()),
        CGSize::new(f32::from(size.width).into(), f32::from(size.height).into()),
    )
}

/// The AppKit view of `video`.
fn video_view(video: &HostedVideo) -> Retained<NSView> {
    let view: *mut NSView = video.view().cast();
    // SAFETY: it is an NSView, which `video` holds.
    unsafe { Retained::retain(view) }.expect("a view")
}

/// A line of text in the middle.
fn label(font: &NSFont, mtm: MainThreadMarker) -> Retained<NSTextField> {
    let label = NSTextField::labelWithString(&NSString::new(), mtm);
    label.setFont(Some(font));
    label.setAlignment(NSTextAlignment::Center);
    label.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
    label
}

fn set_text(label: &NSTextField, text: Option<&str>) {
    label.setHidden(text.is_none());
    label.setStringValue(&NSString::from_str(text.unwrap_or_default()));
}

/// The cover of `track`, or a note if there is none that AppKit can read.
fn cover(track: &Track) -> Option<Retained<NSImage>> {
    let own = (track.cover.as_ref())
        .and_then(|cover| NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(cover)));
    own.or_else(|| symbol(NO_COVER, "No cover"))
}

/// A symbol of the system, which `says` describes for VoiceOver.
fn symbol(name: &str, says: &str) -> Option<Retained<NSImage>> {
    NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(name),
        Some(&NSString::from_str(says)),
    )
}

/// The symbol of a control, which `says` describes for VoiceOver. It is the
/// first one of `names` that this version of macOS has.
fn control(names: &[&str], says: &str) -> Option<Retained<NSImage>> {
    let image = names.iter().find_map(|name| symbol(name, says))?;
    sized(&image, NSImageSymbolScale::Large)
}

/// The symbol of the volume `volume`. Before macOS 13, all of its waves show at
/// each volume that is not 0.
fn speaker(volume: f32) -> Option<Retained<NSImage>> {
    let name = volume::symbol(volume);
    let method = sel!(imageWithSystemSymbolName:variableValue:accessibilityDescription:);
    let image = if NSImage::class().class_method(method).is_some() {
        NSImage::imageWithSystemSymbolName_variableValue_accessibilityDescription(
            &NSString::from_str(name),
            volume.into(),
            Some(&NSString::from_str(VOLUME)),
        )
    } else {
        symbol(name, VOLUME)
    };
    image.and_then(|image| sized(&image, NSImageSymbolScale::Medium))
}

/// `symbol` in the size and weight of the symbols of the bar.
fn sized(symbol: &NSImage, scale: NSImageSymbolScale) -> Option<Retained<NSImage>> {
    // SAFETY: the weight is a constant of AppKit.
    let weight = unsafe { NSFontWeightMedium };
    symbol.imageWithSymbolConfiguration(
        &NSImageSymbolConfiguration::configurationWithPointSize_weight_scale(
            SYMBOL_POINTS,
            weight,
            scale,
        ),
    )
}
