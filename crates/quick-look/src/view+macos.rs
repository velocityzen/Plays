//! The view of a preview: the picture or the cover, and the controls.

use std::cell::{Cell, OnceCell, RefCell};
use std::time::Instant;

use gpui::{Background, Bounds, HostedVideo, Pixels, Upscaling, Video, black, point, px, size};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, Sel};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAccessibility, NSAnimatablePropertyContainer, NSAppearance, NSAppearanceCustomization,
    NSAppearanceNameDarkAqua, NSButton, NSColor, NSEvent, NSFont, NSImage, NSImageScaling,
    NSImageView, NSLineBreakMode, NSSlider, NSTextAlignment, NSTextField, NSTrackingArea,
    NSTrackingAreaOptions, NSView, NSVisualEffectBlendingMode, NSVisualEffectMaterial,
    NSVisualEffectState, NSVisualEffectView,
};
use objc2_foundation::{NSData, NSRect, NSString};

use crate::controls::{Fade, Pointer};
use crate::layout::{Bar, Places};
use crate::preview::{Content, Preview, Shown, Track};

/// The heading over the reason that a file cannot play, as in the app.
const CANT_PLAY: &str = "Can't play this file";
/// The symbol for a sound without a cover.
const NO_COVER: &str = "music.note";
/// The roundness of the panel with the controls.
const CORNER: f64 = 10.0;

/// The parts of a preview's view, from the back to the front.
pub struct Parts {
    /// The picture, or none without a GPU.
    video: RefCell<Option<HostedVideo>>,
    cover: Retained<NSImageView>,
    title: Retained<NSTextField>,
    line: Retained<NSTextField>,
    controls: Retained<NSVisualEffectView>,
    play: Retained<NSButton>,
    slider: Retained<NSSlider>,
    times: Retained<NSTextField>,
}

/// What the view holds.
pub struct Ivars {
    parts: OnceCell<Parts>,
    content: RefCell<Content>,
    fade: Cell<Fade>,
    /// Whether the play button says pause.
    says_pause: Cell<Option<bool>>,
    /// Whether the controls are faded in.
    faded_in: Cell<bool>,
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

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            let mut fade = self.ivars().fade.get();
            fade.pointer_left();
            self.ivars().fade.set(fade);
        }
    }
);

impl PreviewView {
    /// Creates the view with nothing in it. `target` gets `toggle` when the
    /// user presses the button, and `move_to` when they move the slider.
    pub fn new(
        frame: NSRect,
        target: &AnyObject,
        toggle: Sel,
        move_to: Sel,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars {
            parts: OnceCell::new(),
            content: RefCell::new(Content::Opening),
            fade: Cell::new(Fade::new(Instant::now())),
            says_pause: Cell::new(None),
            faded_in: Cell::new(true),
        });
        // SAFETY: NSView's own initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        this.setWantsLayer(true);
        let parts = Parts::new(target, (toggle, move_to), mtm);
        if let Some(video) = parts.video.borrow().as_ref() {
            this.addSubview(&video_view(video));
        }
        this.addSubview(&parts.cover);
        this.addSubview(&parts.title);
        this.addSubview(&parts.line);
        this.addSubview(&parts.controls);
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
        if let Some(shown) = preview.shown() {
            self.show_picture(&shown);
        }
        let playing = preview.is_playing();
        self.update_controls(preview, playing);
        let is_shown = match content {
            Content::Video(..) => self.ivars().fade.get().is_shown(playing, now),
            Content::Opening | Content::Sound(_) | Content::Failed(_) => true,
        };
        if self.ivars().faded_in.replace(is_shown) != is_shown {
            let alpha = if is_shown { 1.0 } else { 0.0 };
            self.parts().controls.animator().setAlphaValue(alpha);
        }
    }

    /// Takes the picture away, as its player ends.
    pub fn clear(&self) {
        if let Some(video) = self.parts().video.borrow_mut().as_mut() {
            video.clear();
        }
    }

    /// Shows the parts for `content`, and hides the others.
    fn show_content(&self, content: &Content) {
        self.ivars().content.replace(content.clone());
        let parts = self.parts();
        let (title, line) = match content {
            Content::Opening | Content::Video(..) => (None, None),
            Content::Sound(track) => (Some(track.title.as_str()), track.artist.as_deref()),
            Content::Failed(reason) => (Some(CANT_PLAY), Some(reason.as_str())),
        };
        set_text(&parts.title, title);
        set_text(&parts.line, line);
        let track = match content {
            Content::Sound(track) => Some(track),
            _ => None,
        };
        parts.cover.setHidden(track.is_none());
        if let Some(track) = track {
            parts.cover.setImage(cover(track).as_deref());
        }
        let plays = matches!(content, Content::Video(..) | Content::Sound(_));
        parts.controls.setHidden(!plays);
        // Over a picture, the controls are dark in the light appearance too.
        let dark = matches!(content, Content::Video(..));
        // SAFETY: the name is a constant of AppKit.
        let dark = dark.then_some(unsafe { NSAppearanceNameDarkAqua });
        let appearance = dark.and_then(NSAppearance::appearanceNamed);
        parts.controls.setAppearance(appearance.as_deref());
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
        parts.line.setFrame(places.line);
        parts.controls.setFrame(places.controls);
        let bar = Bar::new(places.controls.size);
        parts.play.setFrame(bar.play);
        parts.slider.setFrame(bar.slider);
        parts.times.setFrame(bar.times);
    }

    /// Draws the picture, and the ones after it when they are due.
    fn show_picture(&self, shown: &Shown) {
        let mut video = self.parts().video.borrow_mut();
        let Some(video) = video.as_mut() else {
            return;
        };
        let view = self.bounds().size;
        let bounds: Bounds<Pixels> = Bounds::new(
            point(px(0.), px(0.)),
            size(px(view.width as f32), px(view.height as f32)),
        );
        let (image_buffer, look) = shown.feed.for_drawing(&shown.frame, shown.tone);
        video.show(
            shown.framing.fit(bounds, false),
            image_buffer,
            look,
            shown.framing.content(),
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
            parts.play.setImage(self::symbol(symbol, says).as_deref());
        }
        let duration = preview.duration();
        parts.slider.setEnabled(duration.is_some());
        parts.slider.setMaxValue(duration.unwrap_or(1.0));
        parts.slider.setDoubleValue(preview.position());
        let times = NSString::from_str(&preview.times());
        if !parts.times.stringValue().isEqualToString(&times) {
            parts.times.setStringValue(&times);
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

    fn pointer_moved(&self, event: &NSEvent) {
        let at = self.convertPoint_fromView(event.locationInWindow(), None);
        let controls = self.parts().controls.frame();
        let pointer = if self.mouse_inRect(at, controls) {
            Pointer::Controls
        } else {
            Pointer::Elsewhere
        };
        let mut fade = self.ivars().fade.get();
        fade.pointer_moved(pointer, Instant::now());
        self.ivars().fade.set(fade);
    }
}

impl Parts {
    fn new(target: &AnyObject, (toggle, move_to): (Sel, Sel), mtm: MainThreadMarker) -> Self {
        let cover = NSImageView::new(mtm);
        cover.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
        cover.setContentTintColor(Some(&NSColor::tertiaryLabelColor()));
        let title = label(&NSFont::boldSystemFontOfSize(15.0), mtm);
        let line = label(&NSFont::systemFontOfSize(13.0), mtm);
        line.setTextColor(Some(&NSColor::secondaryLabelColor()));
        line.setLineBreakMode(NSLineBreakMode::ByWordWrapping);
        line.setMaximumNumberOfLines(3);

        let controls = NSVisualEffectView::new(mtm);
        controls.setMaterial(NSVisualEffectMaterial::Popover);
        controls.setBlendingMode(NSVisualEffectBlendingMode::WithinWindow);
        controls.setState(NSVisualEffectState::Active);
        controls.setWantsLayer(true);
        if let Some(layer) = controls.layer() {
            layer.setCornerRadius(CORNER);
            layer.setMasksToBounds(true);
        }
        let play = NSButton::new(mtm);
        play.setTitle(&NSString::new());
        play.setBordered(false);
        play.setContentTintColor(Some(&NSColor::labelColor()));
        // SAFETY: the target is the controller, which has both methods, and
        // which holds the view for as long as it is there.
        unsafe {
            play.setTarget(Some(target));
            play.setAction(Some(toggle));
        }
        let slider = NSSlider::new(mtm);
        slider.setContinuous(true);
        slider.setAccessibilityLabel(Some(&NSString::from_str("Position")));
        // SAFETY: as for the button.
        unsafe {
            slider.setTarget(Some(target));
            slider.setAction(Some(move_to));
        }
        let times = label(
            &NSFont::monospacedDigitSystemFontOfSize_weight(11.0, 0.0),
            mtm,
        );
        times.setAlignment(NSTextAlignment::Right);
        controls.addSubview(&play);
        controls.addSubview(&slider);
        controls.addSubview(&times);
        Self {
            video: RefCell::new(HostedVideo::new()),
            cover,
            title,
            line,
            controls,
            play,
            slider,
            times,
        }
    }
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
