//! Tests that can't run on a machine for what it lacks, as files left out
//! of the repository or a hardware encoder: each says so, and is listed
//! in the file `PLAYS_SKIPPED` names, for `script/skipped` to sum up; or,
//! where `PLAYS_REQUIRE` names what it needs, as
//! `PLAYS_REQUIRE=assets,encoder` on a machine that should have them, it
//! fails.

use std::fs::OpenOptions;
use std::io::{self, Write as _};
use std::path::Path;

/// What a test needs that a machine may lack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    /// Files put in `ignore/`, too big or someone else's to commit.
    Assets,
    /// A hardware video encoder.
    Encoder,
    /// Fonts a system has, as macOS's.
    Fonts,
    /// A GPU, as one that imports DMA-BUFs' images.
    Gpu,
    /// A GPU that declines a stream it can't decode, so that the decoder
    /// goes on in software, as VideoToolbox declines MPEG-2 and H.264
    /// wider than 4096 pixels.
    Fallback,
    /// A Wayland compositor, with what a test drives it by.
    Wayland,
    /// An X server a test starts of its own: Xvfb.
    X11,
    /// A shell to ask, as fish, Nushell or zsh.
    Shell,
    /// A user permissions hold back, which root isn't.
    Unprivileged,
    /// An address on a network, besides this computer's own (loopback).
    Network,
    /// Sending to a group on that network (multicast), as mDNS does. macOS
    /// refuses it to a program that isn't let on the local network, as a
    /// test on GitHub's macOS runner isn't.
    Multicast,
    /// A keychain to keep secrets in, unlocked: macOS's, or the Secret
    /// Service on Linux.
    Keychain,
    /// Counts of the energy a process uses, as a Mac keeps. A virtual
    /// machine, as a CI runner's, counts none.
    Energy,
}

impl Need {
    /// Every need, in order.
    pub const ALL: [Self; 13] = [
        Self::Assets,
        Self::Encoder,
        Self::Fonts,
        Self::Gpu,
        Self::Fallback,
        Self::Wayland,
        Self::X11,
        Self::Shell,
        Self::Unprivileged,
        Self::Network,
        Self::Multicast,
        Self::Keychain,
        Self::Energy,
    ];

    /// Its name, in `PLAYS_REQUIRE` and the list.
    pub fn name(self) -> &'static str {
        match self {
            Self::Assets => "assets",
            Self::Encoder => "encoder",
            Self::Fonts => "fonts",
            Self::Gpu => "gpu",
            Self::Fallback => "fallback",
            Self::Wayland => "wayland",
            Self::X11 => "x11",
            Self::Shell => "shell",
            Self::Unprivileged => "unprivileged",
            Self::Network => "network",
            Self::Multicast => "multicast",
            Self::Keychain => "keychain",
            Self::Energy => "energy",
        }
    }
}

/// The test on this thread, needing `need`, goes unchecked, as `why`
/// says: said, and listed where `PLAYS_SKIPPED` names a file.
///
/// # Panics
///
/// Where `PLAYS_REQUIRE`, names split by commas, names `need`, or is
/// `all`: the test fails instead.
pub fn skip(need: Need, why: &str) {
    let required = std::env::var("PLAYS_REQUIRE").unwrap_or_default();
    let list = std::env::var_os("PLAYS_SKIPPED");
    let thread = std::thread::current();
    let test = thread.name().unwrap_or_default();
    skip_as(need, why, &required, list.as_deref().map(Path::new), test);
}

/// `skip`, `required` and `list` as the environment says, the test
/// `test`.
fn skip_as(need: Need, why: &str, required: &str, list: Option<&Path>, test: &str) {
    assert!(
        !requires(required, need),
        "{why}: PLAYS_REQUIRE requires {}",
        need.name()
    );
    eprintln!("{why}: not checked");
    if let Some(list) = list
        && let Err(err) = append(list, &line(need, why, test))
    {
        eprintln!("not listed in {}: {err}", list.display());
    }
}

/// Whether the GPU `refused` a stream it decodes at other times: said, the
/// test going unchecked. A VM's VideoToolbox, as GitHub's macOS runner has
/// it, refuses a session now and then.
///
/// # Panics
///
/// As `skip`, for a GPU.
pub fn gpu_refused(refused: bool) -> bool {
    if refused {
        skip(
            Need::Gpu,
            "the GPU here refused a stream it decodes at other times",
        );
    }
    refused
}

/// Whether `required`, names split by commas, names `need`; `all` names
/// each.
fn requires(required: &str, need: Need) -> bool {
    required
        .split(',')
        .map(str::trim)
        .any(|name| name == need.name() || name == "all")
}

/// A line of the list: what's needed, why it's unchecked, and the test,
/// split by tabs, none in them.
fn line(need: Need, why: &str, test: &str) -> String {
    let plain = |text: &str| text.replace(['\t', '\n', '\r'], " ");
    format!("{}\t{}\t{}\n", need.name(), plain(why), plain(test))
}

/// `line` put at the end of `list`, in one write, for tests that skip at
/// once, in other processes too, to list each whole.
fn append(list: &Path, line: &str) -> io::Result<()> {
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(list)?
        .write_all(line.as_bytes())
}

#[cfg(test)]
#[path = "tests/lib.rs"]
mod tests;
