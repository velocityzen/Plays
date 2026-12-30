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
/// The size of the bar with the controls, at most, and the space between it and
/// the edges of the preview. All sizes of the bar are those of the bar in the
/// previews of macOS.
const BAR_SIZE: CGSize = CGSize::new(750.0, 36.0);
const BAR_EDGE: f64 = 6.0;
/// The space between an end of the bar and the button there.
const BAR_END: f64 = 10.0;
/// The size of a button.
const BUTTON: CGSize = CGSize::new(32.0, 28.0);
/// The space between the buttons at the left end.
const BUTTON_GAP: f64 = 3.5;
/// The space between the skip buttons and the position, between a time and the
/// slider, and between the length and the buttons at the right end.
const TIME_GAP: f64 = 12.0;
const LENGTH_GAP: f64 = 4.0;
/// The heights of a time and of the slider.
const TIME_HEIGHT: f64 = 15.0;
const SLIDER_HEIGHT: f64 = 20.0;
/// The slider is not shorter than this, as long as other parts can go.
const MIN_SLIDER: f64 = 80.0;
/// The size of the panel with the volume at most, the space between it and the
/// bar, and the space around its slider.
const VOLUME_SIZE: CGSize = CGSize::new(36.0, 130.0);
const VOLUME_GAP: f64 = 6.0;
const VOLUME_END: f64 = 12.0;
/// The height of the badge, and the space beside its text.
const BADGE_HEIGHT: f64 = 22.0;
const BADGE_SIDE: f64 = 8.0;
/// The heights of the title, and of a line under it.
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
    /// The artist and the album of a sound, or the reason of an error. A line
    /// without a text has no height.
    pub lines: [CGRect; 2],
    /// The bar with the controls.
    pub controls: CGRect,
}

impl Places {
    /// Places the parts for `content` in a preview of the size `size`.
    pub fn new(content: &Content, size: CGSize) -> Self {
        let across = (size.width - 2.0 * MARGIN).max(0.0);
        let bar = (size.width - 2.0 * BAR_EDGE).clamp(0.0, BAR_SIZE.width);
        let controls = centered(
            size,
            size.height - BAR_EDGE - BAR_SIZE.height,
            CGSize::new(bar, BAR_SIZE.height),
        );
        let row = |top: f64, height: f64| centered(size, top, CGSize::new(across, height));
        if let Content::Failed(_) = content {
            let height = TITLE_HEIGHT + REASON_HEIGHT;
            let top = ((size.height - height) / 2.0).max(0.0);
            return Self {
                cover: CGRect::ZERO,
                title: row(top, TITLE_HEIGHT),
                lines: [
                    row(top + TITLE_HEIGHT, REASON_HEIGHT),
                    row(top + height, 0.0),
                ],
                controls,
            };
        }
        // The cover fills what the texts and the controls leave, and all of
        // them are in the middle together.
        let second = match content {
            Content::Sound(track) if track.details().len() > 1 => LINE_HEIGHT,
            _ => 0.0,
        };
        let texts = TITLE_HEIGHT + LINE_HEIGHT + second;
        let room = controls.origin.y - 3.0 * MARGIN - texts;
        let side = room.min(across).max(0.0);
        let top = MARGIN + (room - side).max(0.0) / 2.0;
        let title = top + side + MARGIN;
        Self {
            cover: centered(size, top, CGSize::new(side, side)),
            title: row(title, TITLE_HEIGHT),
            lines: [
                row(title + TITLE_HEIGHT, LINE_HEIGHT),
                row(title + TITLE_HEIGHT + LINE_HEIGHT, second),
            ],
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

/// The places of the controls in their bar, from the left to the right.
#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub play: CGRect,
    /// The buttons that skip back and forward, on both sides of the play
    /// button.
    pub skips: Option<[CGRect; 2]>,
    /// The position and the length, on both sides of the slider.
    pub times: Option<[CGRect; 2]>,
    pub slider: CGRect,
    /// The buttons at the right end.
    pub buttons: Vec<CGRect>,
}

impl Bar {
    /// Places the controls in a bar of the size `size`, with as many buttons at
    /// the right end as `buttons`. The text of a time is `time` wide.
    ///
    /// If the bar is too narrow for all of them, the times go first, and then
    /// the buttons that skip.
    pub fn new(size: CGSize, time: f64, buttons: usize) -> Self {
        let all = Self::with(size, Some(time), true, buttons);
        let or = |bar: Self, time, skips| match bar.slider.size.width < MIN_SLIDER {
            true => Self::with(size, time, skips, buttons),
            false => bar,
        };
        or(or(all, None, true), None, false)
    }

    fn with(size: CGSize, time: Option<f64>, skips: bool, buttons: usize) -> Self {
        let place = |left: f64, part: CGSize| {
            let top = (size.height - part.height) / 2.0;
            CGRect::new(CGPoint::new(left, top), part)
        };
        let step = BUTTON.width + BUTTON_GAP;
        let left = |at: f64| place(BAR_END + at * step, BUTTON);
        let (play, skips, count) = match skips {
            true => (left(1.0), Some([left(0.0), left(2.0)]), 3.0),
            false => (left(0.0), None, 1.0),
        };
        let mut start = BAR_END + count * step - BUTTON_GAP + TIME_GAP;
        let first = (size.width - BAR_END - buttons as f64 * BUTTON.width).max(start);
        let buttons = (0..buttons).map(|at| place(first + at as f64 * BUTTON.width, BUTTON));
        let mut end = first - LENGTH_GAP;
        let times = time.map(|width| {
            let text = CGSize::new(width, TIME_HEIGHT);
            let times = [place(start, text), place(end - width, text)];
            start += width + TIME_GAP;
            end -= width + TIME_GAP;
            times
        });
        Self {
            play,
            skips,
            times,
            slider: place(start, CGSize::new((end - start).max(0.0), SLIDER_HEIGHT)),
            buttons: buttons.collect(),
        }
    }
}

/// Returns the place of the panel with the volume, over the button `button` of
/// the bar `bar`. Both are places in the preview.
pub fn volume(bar: CGRect, button: CGRect) -> CGRect {
    let bottom = bar.origin.y - VOLUME_GAP;
    let room = (bottom - BAR_EDGE).max(0.0);
    let height = VOLUME_SIZE.height.min(room);
    let middle = button.origin.x + button.size.width / 2.0;
    CGRect::new(
        CGPoint::new(middle - VOLUME_SIZE.width / 2.0, bottom - height),
        CGSize::new(VOLUME_SIZE.width, height),
    )
}

/// Returns the place of the slider in the panel with the volume, which has the
/// size `panel`.
pub fn volume_slider(panel: CGSize) -> CGRect {
    CGRect::new(
        CGPoint::new((panel.width - SLIDER_HEIGHT) / 2.0, VOLUME_END),
        CGSize::new(SLIDER_HEIGHT, (panel.height - 2.0 * VOLUME_END).max(0.0)),
    )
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
