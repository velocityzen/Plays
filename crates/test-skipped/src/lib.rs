//! Reports tests that cannot run because the computer lacks something, such as
//! a GPU.
//!
//! A test calls [`skip`] with the [`Need`] and the reason, and then returns.
//! Two environment variables change what happens:
//!
//! - `PLAYS_SKIPPED` is the path of a file. Each skipped test adds a line to
//!   it. The script `script/skipped` makes a summary from this file.
//! - `PLAYS_REQUIRE` is a list of needs that this computer must have, such as
//!   `assets,encoder`. A test that lacks one of them fails.

use std::fs::OpenOptions;
use std::io::{self, Write as _};
use std::path::Path;

/// Something that a test needs and that a computer can lack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    /// Files in the folder `ignore`, which are too large or not free to share.
    Assets,
    /// A hardware video encoder.
    Encoder,
    /// Fonts of the operating system, such as those of macOS.
    Fonts,
    /// A GPU with the necessary functions, such as the import of images from a
    /// DMA-BUF.
    Gpu,
    /// A GPU that refuses streams that it cannot decode, so that the decoder
    /// changes to software.
    ///
    /// For example, VideoToolbox refuses MPEG-2, and H.264 with a width of
    /// more than 4096 pixels.
    Fallback,
    /// A Wayland compositor that a test can control.
    Wayland,
    /// The X server Xvfb, which a test starts by itself.
    X11,
    /// The program `dbus-daemon`, which a test starts by itself.
    Bus,
    /// A shell, such as fish, Nushell or zsh.
    Shell,
    /// A user without root permissions, because file permissions do not apply
    /// to root.
    Unprivileged,
    /// A network address other than the loopback address of the computer.
    Network,
    /// Permission to send to a multicast group on the network, as mDNS does.
    ///
    /// macOS refuses this to programs without access to the local network,
    /// such as a test on a GitHub runner.
    Multicast,
    /// An unlocked place for secrets: the keychain on macOS, or the Secret
    /// Service on Linux.
    Keychain,
    /// The energy counters of a process, which a Mac has. A virtual machine
    /// does not count energy.
    Energy,
}

impl Need {
    /// All needs.
    pub const ALL: [Self; 14] = [
        Self::Assets,
        Self::Encoder,
        Self::Fonts,
        Self::Gpu,
        Self::Fallback,
        Self::Wayland,
        Self::X11,
        Self::Bus,
        Self::Shell,
        Self::Unprivileged,
        Self::Network,
        Self::Multicast,
        Self::Keychain,
        Self::Energy,
    ];

    /// Returns the name of the need, as `PLAYS_REQUIRE` and the file of
    /// skipped tests use it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Assets => "assets",
            Self::Encoder => "encoder",
            Self::Fonts => "fonts",
            Self::Gpu => "gpu",
            Self::Fallback => "fallback",
            Self::Wayland => "wayland",
            Self::X11 => "x11",
            Self::Bus => "bus",
            Self::Shell => "shell",
            Self::Unprivileged => "unprivileged",
            Self::Network => "network",
            Self::Multicast => "multicast",
            Self::Keychain => "keychain",
            Self::Energy => "energy",
        }
    }
}

/// Reports that the current test is skipped because of `need`. The test must
/// return after this call.
///
/// `why` is the reason in words. It is written to the standard error output.
/// If the variable `PLAYS_SKIPPED` contains the path of a file, a line for the
/// test is added there.
///
/// # Panics
///
/// Panics if the variable `PLAYS_REQUIRE` contains the name of `need` or the
/// word `all`. The names in it are separated by commas.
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

/// Skips the current test if the GPU refused a stream that it normally
/// decodes. Returns `refused`.
///
/// This happens sometimes with VideoToolbox in a virtual machine, such as the
/// macOS runner of GitHub.
///
/// # Panics
///
/// Panics if `refused` is `true` and `PLAYS_REQUIRE` contains `gpu` or `all`.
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
