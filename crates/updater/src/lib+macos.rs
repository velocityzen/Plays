//! macOS's code signatures, checked on an update before it's swapped in.

use std::path::Path;
use std::process::Command;

use crate::{Error, Result};

/// That the app at `staged` passes `codesign --verify --strict`, and is
/// signed by the team that signed the one at `running`, if a team did.
/// Elsewhere the feed's signature is all there is.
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
    let team = |app: &Path| -> Result<Option<String>> {
        let shown = Command::new("/usr/bin/codesign")
            .args(["--display", "--verbose=2"])
            .arg(app)
            .output()?;
        Ok(String::from_utf8_lossy(&shown.stderr)
            .lines()
            .find_map(|line| line.strip_prefix("TeamIdentifier="))
            .filter(|team| *team != "not set")
            .map(str::to_owned))
    };
    if let Some(running_team) = team(running)?
        && team(staged)?.as_ref() != Some(&running_team)
    {
        return Err(Error::CodeSignature(format!(
            "it isn't signed by team {running_team}"
        )));
    }
    Ok(())
}
