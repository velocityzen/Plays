//! The size of a preview, and the places of its parts.
//!
//! All sizes are in points, counted from the top left corner of the preview.

use objc2_core_foundation::{CGPoint, CGRect, CGSize};

use crate::preview::Content;

/// The size of the preview of a sound.
const SOUND_SIZE: CGSize = CGSize::new(440.0, 420.0);
/// The size of the preview of a file that cannot play.
const FAILED_SIZE: CGSize = CGSize::new(440.0, 220.0);
/// The size of a preview before the file is open.
const OPENING_SIZE: CGSize = CGSize::new(640.0, 360.0);
/// The smallest width of the preview of a video, to have room for its
/// controls.
const MIN_VIDEO_WIDTH: f64 = 320.0;
/// The part of the screen that the preview of a video fills at most.
const SCREEN_PART: f64 = 0.8;

/// The space around the parts.
const MARGIN: f64 = 12.0;
/// The size of the panel with the controls.
const CONTROLS_SIZE: CGSize = CGSize::new(520.0, 40.0);
/// The sides of the play button, and the height of the slider.
const BUTTON: f64 = 24.0;
/// The space between the controls.
const GAP: f64 = 8.0;
/// The size of the text with the times.
const TIMES_SIZE: CGSize = CGSize::new(104.0, 16.0);
/// The height of the badge, and the space beside its text.
const BADGE_HEIGHT: f64 = 22.0;
const BADGE_SIDE: f64 = 8.0;
/// The heights of the title, and of the line under it.
const TITLE_HEIGHT: f64 = 22.0;
const LINE_HEIGHT: f64 = 18.0;
/// The height of the reason that a file cannot play.
const REASON_HEIGHT: f64 = 54.0;

/// Returns the size that a preview asks for, on a screen of the size
/// `screen`.
///
/// A video has its own size in pixels, or less if the screen is too small.
pub fn wanted_size(content: &Content, screen: CGSize) -> CGSize {
    match *content {
        Content::Opening => OPENING_SIZE,
        Content::Sound(_) => SOUND_SIZE,
        Content::Failed(_) => FAILED_SIZE,
        Content::Video(width, height) => {
            let (width, height) = (f64::from(width.max(1.0)), f64::from(height.max(1.0)));
            let room =
                (screen.width * SCREEN_PART / width).min(screen.height * SCREEN_PART / height);
            // Enlarged for the controls, unless the screen is too small.
            let scale = (MIN_VIDEO_WIDTH / width).max(1.0).min(room);
            CGSize::new((width * scale).round(), (height * scale).round())
        }
    }
}

/// The places of the parts of a preview.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Places {
    /// The cover of a sound.
    pub cover: CGRect,
    /// The title of a sound, or the heading of an error.
    pub title: CGRect,
    /// The artist of a sound, or the reason of an error.
    pub line: CGRect,
    /// The panel with the controls.
    pub controls: CGRect,
}

impl Places {
    /// Places the parts for `content` in a preview of the size `size`.
    pub fn new(content: &Content, size: CGSize) -> Self {
        let across = (size.width - 2.0 * MARGIN).max(0.0);
        let controls = centered(
            size,
            size.height - MARGIN - CONTROLS_SIZE.height,
            CGSize::new(CONTROLS_SIZE.width.min(across), CONTROLS_SIZE.height),
        );
        let row = |top: f64, height: f64| centered(size, top, CGSize::new(across, height));
        if let Content::Failed(_) = content {
            let height = TITLE_HEIGHT + REASON_HEIGHT;
            let top = ((size.height - height) / 2.0).max(0.0);
            return Self {
                cover: CGRect::ZERO,
                title: row(top, TITLE_HEIGHT),
                line: row(top + TITLE_HEIGHT, REASON_HEIGHT),
                controls,
            };
        }
        // The cover fills what the texts and the controls leave, and all of
        // them are in the middle together.
        let texts = TITLE_HEIGHT + LINE_HEIGHT;
        let room = controls.origin.y - 3.0 * MARGIN - texts;
        let side = room.min(across).max(0.0);
        let top = MARGIN + (room - side).max(0.0) / 2.0;
        let title = top + side + MARGIN;
        Self {
            cover: centered(size, top, CGSize::new(side, side)),
            title: row(title, TITLE_HEIGHT),
            line: row(title + TITLE_HEIGHT, LINE_HEIGHT),
            controls,
        }
    }
}

/// Returns the place of the badge, whose text has the size `text`.
pub fn badge(text: CGSize) -> CGRect {
    CGRect::new(
        CGPoint::new(MARGIN, MARGIN),
        CGSize::new((text.width + 2.0 * BADGE_SIDE).ceil(), BADGE_HEIGHT),
    )
}

/// Returns the place of the text in the badge, which has the size `badge`.
pub fn badge_text(badge: CGSize, text: CGSize) -> CGRect {
    CGRect::new(
        CGPoint::new(BADGE_SIDE, (badge.height - text.height) / 2.0),
        CGSize::new(badge.width - 2.0 * BADGE_SIDE, text.height),
    )
}

/// The places of the controls in their panel.
#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub play: CGRect,
    pub slider: CGRect,
    pub times: CGRect,
    /// The buttons of the menus.
    pub menus: Vec<CGRect>,
}

impl Bar {
    /// Places the controls in a panel of the size `size`, with buttons for as
    /// many menus as `menus`. If it is too narrow for all of them, there is no
    /// text with the times.
    pub fn new(size: CGSize, menus: usize) -> Self {
        let middle = |height: f64| (size.height - height) / 2.0;
        let button = |left: f64| {
            CGRect::new(
                CGPoint::new(left, middle(BUTTON)),
                CGSize::new(BUTTON, BUTTON),
            )
        };
        let play = button(MARGIN);
        let left = MARGIN + BUTTON + GAP;
        let from_right = |at: usize| (menus - at) as f64 * (BUTTON + GAP);
        let end = size.width - MARGIN + GAP;
        let buttons = (0..menus).map(|at| button((end - from_right(at)).max(left)));
        let right = (size.width - MARGIN - from_right(0)).max(left);
        let has_times = right - left >= 2.0 * TIMES_SIZE.width;
        let times = if has_times { TIMES_SIZE.width } else { 0.0 };
        let gap = if has_times { GAP } else { 0.0 };
        let slider = right - left - times - gap;
        Self {
            play,
            slider: CGRect::new(
                CGPoint::new(left, middle(BUTTON)),
                CGSize::new(slider, BUTTON),
            ),
            times: CGRect::new(
                CGPoint::new(right - times, middle(TIMES_SIZE.height)),
                CGSize::new(times, TIMES_SIZE.height),
            ),
            menus: buttons.collect(),
        }
    }
}

/// A part of the size `part`, `top` under the top edge, in the middle between
/// the left and the right edge.
fn centered(size: CGSize, top: f64, part: CGSize) -> CGRect {
    let left = ((size.width - part.width) / 2.0).round();
    CGRect::new(CGPoint::new(left, top.round()), part)
}

#[cfg(test)]
#[path = "tests/layout.rs"]
mod tests;
