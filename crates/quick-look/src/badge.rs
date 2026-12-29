//! The badge on an HDR video, which names the kind of its HDR.

use media::details::{Enhancement, VideoDetails};
use media::picture::Offered;

/// Returns the text of the badge, such as `HDR10+` or `Dolby Vision 7 FEL`, or
/// `None` for SDR.
///
/// `offered` is what the pictures bring with them, which is known after the
/// first one. The number after `Dolby Vision` is the profile. `FEL` and `MEL`
/// are the full and the minimal enhancement layer, which are the two kinds of
/// the second layer of profile 7.
pub fn badge(video: &VideoDetails, offered: Offered) -> Option<String> {
    let layer = video.enhancement.map(|layer| match layer {
        Enhancement::Full => "FEL",
        Enhancement::Minimal => "MEL",
    });
    match (&video.dolby_vision, layer) {
        (Some(dolby_vision), Some(layer)) => {
            return Some(format!("Dolby Vision {} {layer}", dolby_vision.name));
        }
        (Some(dolby_vision), None) => return Some(format!("Dolby Vision {}", dolby_vision.name)),
        // The layer has a track of its own. Only profile 7 has such a layer.
        (None, Some(layer)) => return Some(format!("Dolby Vision 7 {layer}")),
        (None, None) => {}
    }
    let name = match video.transfer {
        Some("smpte2084") if offered == Offered::Hdr10Plus => "HDR10+",
        Some("smpte2084") => "HDR10",
        Some("arib-std-b67") => "HLG",
        // ProRes RAW, which Plays develops into HDR.
        _ if video.hdr() => "HDR",
        _ => return None,
    };
    Some(name.into())
}

#[cfg(test)]
#[path = "tests/badge.rs"]
mod tests;
