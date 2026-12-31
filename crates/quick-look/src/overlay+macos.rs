//! The subtitles over the picture of a preview.

use std::sync::Arc;
use std::sync::mpsc::Receiver;

use gpui::{DevicePixels, HostedScene, RenderImage, SharedString, Size, WindowTextSystem, px};
use media::framing::Framing;
use objc2::rc::Retained;
use objc2_app_kit::{NSView, NSWindowOrderingMode};
use objc2_core_foundation::CGRect;
use subtitles::render::theme::LAYOUT_HEIGHT;
use subtitles::render::{CueLayout, Places, paint_cues};
use subtitles::{FontLoader as _, Showing, SubtitleStyle, same_cues};

/// The font of the system.
const FONT: SharedString = SharedString::new_static(".SystemUIFont");

/// The subtitles to show, and where.
pub struct Cues<'a> {
    pub cues: Showing,
    /// The files of the fonts that they bring.
    pub fonts: &'a Receiver<Vec<Vec<u8>>>,
    /// The place of the picture in the preview.
    pub picture: CGRect,
    pub framing: Framing,
    /// The top edge of the controls in the preview, if they show.
    pub controls_top: Option<f64>,
}

/// The view with the subtitles. It is created when the first ones show.
#[derive(Default)]
pub enum Overlay {
    #[default]
    NotYet,
    /// There is no GPU to draw with.
    Impossible,
    Made(Box<Made>),
}

/// The view, and what it needs to draw.
pub struct Made {
    scene: HostedScene,
    text: WindowTextSystem,
    /// The places of the lines in the last picture, which they keep.
    places: Places,
    style: SubtitleStyle,
    /// What it shows, or `None` while it is hidden.
    drawn: Option<Drawn>,
    /// The images in the last picture, which the renderer keeps.
    images: Vec<Arc<RenderImage>>,
}

/// A picture of the subtitles.
struct Drawn {
    cues: Showing,
    size: Size<DevicePixels>,
    framing: Framing,
    controls_top: Option<f32>,
}

impl Overlay {
    /// Shows `wanted` in `parent`, over its subview `video`.
    pub fn show(&mut self, wanted: &Cues, parent: &NSView, video: &NSView) {
        if let Self::NotYet = self
            && !wanted.cues.is_empty()
        {
            *self = Made::new(parent, video)
                .map_or(Self::Impossible, |made| Self::Made(Box::new(made)));
        }
        if let Self::Made(made) = self {
            made.show(wanted);
        }
    }

    /// Takes the view away.
    pub fn clear(&mut self) {
        if let Self::Made(made) = std::mem::take(self) {
            made.view().removeFromSuperview();
        }
    }
}

impl Made {
    /// Puts an empty view in `parent`, over its subview `video`. Returns
    /// `None` without a GPU.
    fn new(parent: &NSView, video: &NSView) -> Option<Self> {
        let Some(scene) = HostedScene::new() else {
            log::warn!("no GPU to draw subtitles with");
            return None;
        };
        let made = Self {
            text: WindowTextSystem::new(scene.text_system().clone()),
            scene,
            places: Places::default(),
            style: SubtitleStyle::default(),
            drawn: None,
            images: Vec::new(),
        };
        let above = NSWindowOrderingMode::Above;
        parent.addSubview_positioned_relativeTo(&made.view(), above, Some(video));
        Some(made)
    }

    fn view(&self) -> Retained<NSView> {
        let view: *mut NSView = self.scene.view().cast();
        // SAFETY: it is an NSView, which `scene` holds.
        unsafe { Retained::retain(view) }.expect("a view")
    }

    fn show(&mut self, wanted: &Cues) {
        if wanted.cues.is_empty() {
            if self.drawn.take().is_some() {
                self.scene.hide();
                self.keep_images(Vec::new());
            }
            return;
        }
        for files in wanted.fonts.try_iter() {
            self.text.load(files);
        }
        self.view().setFrame(wanted.picture);
        let now = Drawn {
            cues: wanted.cues.clone(),
            size: self.scene.size(),
            framing: wanted.framing,
            controls_top: controls_top(wanted.controls_top, wanted.picture),
        };
        let is_in_place = self.drawn.as_ref().is_some_and(|drawn| {
            (drawn.size, drawn.framing, drawn.controls_top)
                == (now.size, now.framing, now.controls_top)
        });
        let is_same = (self.drawn.as_ref()).is_some_and(|drawn| same_cues(&drawn.cues, &now.cues));
        if is_in_place && is_same {
            return;
        }
        if !is_in_place {
            self.places = Places::default();
        }
        self.draw(now);
    }

    fn draw(&mut self, now: Drawn) {
        let scale = now.size.height.0 as f32 / LAYOUT_HEIGHT;
        if scale <= 0.0 {
            return;
        }
        let mut painter = self.scene.painter(now.size, scale);
        paint_cues(
            CueLayout {
                cues: &now.cues,
                style: &self.style,
                font: &FONT,
                framing: Some(&now.framing),
                places: &mut self.places,
                controls_top: now.controls_top.map(px),
                text_system: &self.text,
            },
            &mut painter,
        );
        self.text.finish_frame();
        // If the screen takes none now, the next tick draws them.
        if self.scene.show(painter) {
            let bitmaps = now.cues.iter().flat_map(|cue| &cue.bitmaps);
            self.keep_images(bitmaps.map(|bitmap| bitmap.image.render_image()).collect());
            self.drawn = Some(now);
        }
    }

    /// Keeps `images`, and releases the ones before that are not in it.
    fn keep_images(&mut self, images: Vec<Arc<RenderImage>>) {
        let before = std::mem::replace(&mut self.images, images);
        for image in before {
            if !self.images.iter().any(|kept| kept.id == image.id) {
                self.scene.drop_image(&image);
            }
        }
    }
}

/// Converts the top edge of the controls from the preview to the layout of the
/// subtitles on `picture`. Returns `None` if the controls are under the
/// picture.
fn controls_top(top: Option<f64>, picture: CGRect) -> Option<f32> {
    let height = picture.size.height;
    let down = top? - picture.origin.y;
    (height > 0.0 && down < height).then_some((down / height) as f32 * LAYOUT_HEIGHT)
}

#[cfg(test)]
#[path = "tests/overlay+macos.rs"]
mod tests;
