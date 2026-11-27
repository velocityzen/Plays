//! A WebVTT cue's settings, which FFmpeg leaves beside its words.

use crate::cue::Placement;

/// Where a WebVTT cue goes whose `settings` set its line: one counted from
/// the top at the top, one from the bottom at the bottom, and one a share
/// of the way down in the third of the picture that holds it.
pub fn line_placement(settings: &str) -> Option<Placement> {
    let line = settings
        .split_whitespace()
        .find_map(|setting| setting.strip_prefix("line:"))?;
    let line = line.split(',').next()?;
    if let Some(share) = line.strip_suffix('%') {
        let share: f64 = share.parse().ok()?;
        (0.0..=100.0).contains(&share).then(|| match share {
            share if share < 100.0 / 3.0 => Placement::Top,
            share if share < 200.0 / 3.0 => Placement::Middle,
            _ => Placement::Bottom,
        })
    } else {
        let line: i32 = line.parse().ok()?;
        Some(if line < 0 {
            Placement::Bottom
        } else {
            Placement::Top
        })
    }
}

#[cfg(test)]
#[path = "tests/settings.rs"]
mod tests;
