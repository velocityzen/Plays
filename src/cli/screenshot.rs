//! `plays screenshot`: a frame of a video saved as Plays saves screenshots,
//! read and converted with FFmpeg in this process, as `plays info` reads,
//! without asking Plays. Settings give what the command line doesn't: the
//! format, the gamma, the tone curve, whether HDR is kept.

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use serde_json::json;

use super::args::ToneMapping;
use super::{Done, Stop, info, show};
use crate::block::screenshot::{self, encoded, file_name};
use crate::files::Folder;
use crate::media::Source;
use crate::media::picture::{self, Look};
use crate::media::still::{self, At};
use crate::settings::{ScreenshotFormat, ScreenshotHdr, Settings};

/// What `plays screenshot` was asked for.
pub struct Asked {
    pub path: OsString,
    pub at: Option<At>,
    pub output: Option<PathBuf>,
    pub tone_mapping: Option<ToneMapping>,
    /// Keep HDR, or tone map it; as Settings say when neither is asked.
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
pub(super) const SETTINGS: &[&str] = &["screenshots", "tone_mapping", "sdr_gamma", "hdr_gamma"];

/// Save the frame `asked` names, then print the file written to `out`, as
/// JSON if `json`, or why not to `err`.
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
    let written = picture::looking(look, || -> anyhow::Result<PathBuf> {
        let frame = still::locate(&source, asked.at.unwrap_or(At::Time(0.0)))?;
        let still = still::grab(&source, None, frame.stream, frame.timestamp, keep_hdr)
            .with_context(|| source.to_string())?;
        // A file is in the format it's named for; one named in a folder is
        // a PNG for video with alpha, as the app saves it.
        if let Destination::Folder(_) = into {
            shots.format = shots.format_for(still.alpha.is_some());
        }
        let bytes = encoded(still, frame.orientation, &shots)?;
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
    });
    let path = match written {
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
