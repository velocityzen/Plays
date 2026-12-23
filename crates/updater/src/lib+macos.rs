//! macOS's code signatures, checked on an update before it's swapped in.

use std::path::Path;
use std::process::Command;

use crate::{Error, Result};

/// That the app at `staged` passes `codesign --verify --strict`, and is
/// signed by the team that signed the one at `running`, if a team did: an
/// error where that can't be read. Elsewhere the feed's signature is all there is.
pub(crate) fn check_code_signature(running: &Path, staged: &Path) -> Result<()> {
    if !staged.is_dir() {
        return Ok(());
    }
    let verified = Command::new("/usr/bin/codesign")
        .args(["--verify", "--strict", "--deep"])
        .arg(staged)
        .output()?;
    if !verified.status.success() {
        let said = String::from_utf8_lossy(&verified.stderr);
        return Err(Error::CodeSignature(
            said.trim().replace(&*staged.to_string_lossy(), "it"),
        ));
    }
    same_team(team(running)?, team(staged)?)
}

/// That the team that signed the install, if one did, signed the update.
fn same_team(running: Option<String>, staged: Option<String>) -> Result<()> {
    match running {
        Some(team) if staged.as_ref() != Some(&team) => Err(Error::CodeSignature(format!(
            "it isn't signed by team {team}"
        ))),
        _ => Ok(()),
    }
}

/// The team that signed the app at `app`: none if it's not signed, or by
/// none, as a build signs its own.
fn team(app: &Path) -> Result<Option<String>> {
    let shown = Command::new("/usr/bin/codesign")
        .args(["--display", "--verbose=2"])
        .arg(app)
        .output()?;
    signer(
        shown.status.success(),
        &String::from_utf8_lossy(&shown.stderr),
    )
    .map_err(|said| Error::CodeSignature(format!("who signed an app can't be read: {said}")))
}

/// The team `codesign` says signed an app, by what it `said` and whether it
/// could show the signature: an error, what it said, where it says neither
/// a team nor that there's none.
fn signer(shown: bool, said: &str) -> std::result::Result<Option<String>, String> {
    let team = said
        .lines()
        .find_map(|line| line.strip_prefix("TeamIdentifier="));
    match team {
        Some("not set") if shown => Ok(None),
        Some(team) if shown => Ok(Some(team.to_owned())),
        None if !shown && said.contains("code object is not signed at all") => Ok(None),
        _ => Err(said.trim().to_owned()),
    }
}

#[cfg(test)]
#[path = "tests/lib+macos.rs"]
mod tests;
