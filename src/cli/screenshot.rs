//! The command `plays screenshot`, which saves one frame of a video as a
//! picture.
//!
//! It reads the video with FFmpeg in this process and does not connect to
//! Plays, like `plays info`. The options that the command line leaves out come
//! from the settings: the file format, the gamma, the tone curve, whether to
//! keep HDR, and how to deinterlace, deblock and deband.

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use serde_json::json;

use super::args::{ColorFormat, ToneMapping};
use super::{Done, Stop, info, show};
use crate::block::screenshot::{self, encoded, file_name};
use crate::files::Folder;
use crate::settings::{ScreenshotFormat, ScreenshotHdr, Settings};
use media::Source;
use media::picture::Look;
use media::still::{self, At, Filtering, Shot};

/// The options of `plays screenshot`.
pub struct Asked {
    pub path: OsString,
    pub at: Option<At>,
    pub output: Option<PathBuf>,
    pub tone_mapping: Option<ToneMapping>,
    /// The color format to read the video as. `None` uses its label.
    pub color_format: Option<ColorFormat>,
    /// Whether to keep HDR instead of tone mapping it to SDR. `None` uses the
    /// settings.
    pub keep_hdr: Option<bool>,
}

/// Where the picture goes.
enum Destination {
    /// This file, replaced if it's there.
    File(PathBuf),
    /// A file in this folder, named for the video and the frame.
    Folder(PathBuf),
}

/// The settings a screenshot reads, all it needs of them: as the app
/// saves one, how it looks.
pub(super) const SETTINGS: &[&str] = &[
    "screenshots",
    "tone_mapping",
    "sdr_gamma",
    "hdr_gamma",
    "deinterlace",
    "deblocking",
    "debanding",
];

/// Saves the frame that `asked` describes, and prints the path of the new
/// file.
///
/// The path goes to `out`, as JSON if `json` is `true`. If the frame cannot be
/// saved, the reason goes to `err` and the exit status is 1.
pub fn screenshot(out: &mut dyn Write, err: &mut dyn Write, json: bool, asked: Asked) -> Done {
    let settings = Settings::load_only(&Folder::app(), SETTINGS);
    let (into, format) = into(asked.output, settings.screenshots.format)?;
    // Settings keep HDR only in a PNG, as the app does.
    let keep_hdr = asked.keep_hdr.unwrap_or(
        settings.screenshots.hdr == ScreenshotHdr::Keep && format == ScreenshotFormat::Png,
    );
    if keep_hdr && format != ScreenshotFormat::Png {
        return Err(Stop::Usage(
            "HDR is kept only in a PNG: name a .png file, or add --sdr".into(),
        ));
    }
    // As Settings start a block, unless asked.
    let tone = asked
        .tone_mapping
        .map_or(settings.tone_mapping, ToneMapping::tone);
    let look = Look {
        gamma: settings.gamma(),
        tone: tone.mapping(),
        colors: asked.color_format.map(ColorFormat::colors),
    };
    let filtering = Filtering {
        filters: settings.filters(),
        second_field: false,
    };
    let source = Source::from_arg(PathBuf::from(&asked.path));
    let mut shots = settings.screenshots;
    shots.format = format;
    shots.hdr = if keep_hdr {
        ScreenshotHdr::Keep
    } else {
        ScreenshotHdr::Sdr
    };
    info::ready();
    let write = || -> anyhow::Result<PathBuf> {
        let frame = still::locate(&source, asked.at.unwrap_or(At::Time(0.0)))?;
        let shot = Shot {
            filtering,
            ..Shot::new(source.clone(), frame.stream, frame.timestamp)
        };
        let still = still::grab(&shot, look, keep_hdr).with_context(|| source.to_string())?;
        // A file is in the format it's named for; one named in a folder is
        // a PNG for video with alpha, as the app saves it.
        if let Destination::Folder(_) = into {
            shots.format = shots.format_for(still.alpha.is_some());
        }
        let bytes = encoded(still, frame.orientation, &shots, look)?;
        match into {
            Destination::File(path) => {
                std::fs::write(&path, &bytes)
                    .map_err(|why| anyhow::anyhow!("can't write {}: {why}", path.display()))?;
                Ok(path)
            }
            Destination::Folder(folder) => {
                let name = file_name(&source.name(), frame.position);
                screenshot::save(&folder, &name, shots.format.extension(), &bytes)
            }
        }
    };
    let path = match write() {
        Ok(path) => path,
        Err(why) => {
            writeln!(err, "plays: {why:#}")?;
            return Err(Stop::Exit(1));
        }
    };
    if json {
        show::pretty(out, &json!({ "path": path }))?;
    } else {
        writeln!(out, "{}", path.display())?;
    }
    Ok(())
}

/// Where `output` says the picture goes, and in which format: a folder,
/// one that's there or named with a slash after it, gets one in `format`;
/// a file named .png or .jpg is in that.
fn into(
    output: Option<PathBuf>,
    format: ScreenshotFormat,
) -> Result<(Destination, ScreenshotFormat), Stop> {
    let Some(path) = output else {
        return Ok((Destination::Folder(PathBuf::from(".")), format));
    };
    let slashed = path
        .as_os_str()
        .to_string_lossy()
        .ends_with(std::path::MAIN_SEPARATOR);
    if path.is_dir() || slashed {
        return Ok((Destination::Folder(path), format));
    }
    let extension = Path::new(&path)
        .extension()
        .map(|extension| extension.to_string_lossy().to_lowercase());
    let format = match extension.as_deref() {
        Some("png") => ScreenshotFormat::Png,
        Some("jpg" | "jpeg") => ScreenshotFormat::Jpeg,
        _ => {
            return Err(Stop::Usage(format!(
                "{}: name a .png or .jpg file, or a folder",
                path.display()
            )));
        }
    };
    Ok((Destination::File(path), format))
}

#[cfg(test)]
#[path = "tests/screenshot.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/screenshot_samples.rs"]
mod samples;
