//! The command `plays preset`, which prints the equalizer presets in files.
//!
//! It reads them in this process and does not connect to Plays. The output is
//! text or JSON.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::{Done, Stop, show};
use crate::equalizer::{BAND_NAMES, gain_label, read_preset};
use media::Bands;

/// Prints the preset in each of `paths` to `out`, as JSON if `json` is `true`.
///
/// If a file cannot be read or has no preset, the reason goes to `err`. The
/// others are still printed, and the exit status is 1.
pub fn preset(out: &mut dyn Write, err: &mut dyn Write, json: bool, paths: &[PathBuf]) -> Done {
    let mut read = Vec::new();
    for path in paths {
        match read_preset(path) {
            Ok((name, bands)) => read.push((path, name, bands)),
            Err(why) => writeln!(err, "plays: could not read {}: {why}", path.display())?,
        }
    }
    if json {
        let values: Vec<Value> = (read.iter())
            .map(|(_, name, bands)| json!({"name": name, "bands": bands}))
            .collect();
        show::files(out, values, paths.len())?;
    } else {
        let texts: Vec<String> = (read.iter())
            .map(|(path, _, bands)| text(path, *bands))
            .collect();
        write!(out, "{}", texts.join("\n"))?;
    }
    if read.len() < paths.len() {
        return Err(Stop::Exit(1));
    }
    Ok(())
}

/// The preset in the file at `path` as text: the file, then a line for each
/// band, the gains lined up.
fn text(path: &Path, bands: Bands) -> String {
    let mut text = format!("{}\n", path.display());
    for (band, gain) in BAND_NAMES.into_iter().zip(bands.gains()) {
        text.push_str(&format!("{band:>6}  {:>8}\n", gain_label(gain)));
    }
    text
}

#[cfg(test)]
#[path = "tests/preset.rs"]
mod tests;
