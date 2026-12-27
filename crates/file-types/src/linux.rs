//! Descriptions of the formats for Linux desktops.
//!
//! A desktop file lists the MIME types that an app opens. An icon theme has an
//! icon for each MIME type.

use crate::{FORMATS, Format};

/// Returns the MIME types of all formats as the value for `MimeType=` in a
/// desktop file. A semicolon follows each one.
pub fn mime_types() -> String {
    FORMATS
        .iter()
        .flat_map(|format| format.mime)
        .map(|mime| format!("{mime};"))
        .collect()
}

/// Returns the content of a desktop file with the current MIME types.
///
/// The new `MimeType=` line replaces the first existing one. If there is none,
/// it is added at the end.
pub fn desktop_file(desktop_file: &str) -> String {
    let line = format!("MimeType={}", mime_types());
    let mut lines: Vec<&str> = desktop_file.lines().collect();
    match lines.iter().position(|l| l.starts_with("MimeType=")) {
        Some(i) => lines[i] = &line,
        None => lines.push(&line),
    }
    lines.iter().map(|l| format!("{l}\n")).collect()
}

/// Returns the file name of the icon for each MIME type, with the format.
///
/// The slash becomes a hyphen, as icon themes require. For example, the icon
/// for `video/x-matroska` is `video-x-matroska.svg`.
pub fn icons() -> Vec<(String, &'static Format)> {
    FORMATS
        .iter()
        .flat_map(|format| {
            format
                .mime
                .iter()
                .map(move |mime| (format!("{}.svg", mime.replace('/', "-")), format))
        })
        .collect()
}
