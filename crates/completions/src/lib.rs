//! Creates shell scripts that complete the command line of a `clap` program.
//!
//! The scripts come from the crates `clap_complete` and
//! `clap_complete_nushell`. This crate adds what they do not support:
//!
//! - In fish, it completes the possible values of positional arguments.
//! - In Nushell, it shows the description of each possible value.
//! - In all shells, an argument with possible values can also accept files.
//!   See [`Files`].
//!
//! Call [`script`] with the shell and the command. The user then installs the
//! result in the way that the shell requires.
//!
//! # Examples
//!
//! ```
//! use clap::{Arg, Command};
//! use completions::{Files, Shell, script};
//!
//! let source = Arg::new("source").value_parser(["disc", "clipboard"]);
//! let mut command = Command::new("player").subcommand(Command::new("open").arg(source));
//! // `player open` accepts the two names and also the path of a playlist.
//! let files = [Files {
//!     path: &["open"],
//!     suffix: ".m3u",
//! }];
//! let fish = script(Shell::Fish, &mut command, "player", &files);
//! assert!(fish.contains("clipboard"));
//! assert!(fish.contains(".m3u"));
//! ```

#![forbid(unsafe_code)]

mod bash;
mod fish;
mod nushell;
mod zsh;

use clap::Command;
use clap_complete_nushell::Nushell;

/// A shell with command line completion.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shell {
    /// GNU Bash.
    Bash,
    /// Zsh.
    Zsh,
    /// The friendly interactive shell, fish.
    Fish,
    /// Nushell.
    Nushell,
}

/// An argument that accepts files in addition to its possible values.
///
/// The shell then also offers folders, and the files whose names end with
/// [`suffix`](Self::suffix). The argument must have possible values. In Zsh,
/// at least one of them must have a help text, because the entry is ignored
/// otherwise.
#[derive(Clone, Copy, Debug)]
pub struct Files<'a> {
    /// The names of the subcommands that lead to the argument, with the
    /// outermost one first. The first positional argument of the last
    /// subcommand accepts files.
    pub path: &'a [&'a str],
    /// The end of the file names to offer, such as `.mkv`.
    pub suffix: &'a str,
}

/// Returns the script that completes `command` in `shell`.
///
/// `bin` is the name of the program that the user types. `files` lists the
/// arguments that also accept files.
pub fn script(shell: Shell, command: &mut Command, bin: &str, files: &[Files]) -> String {
    // Whole before it's handed out: clap panics if it can't write, as to a
    // pipe closed early.
    let mut script = Vec::new();
    let mut generate = |generator| clap_complete::generate(generator, command, bin, &mut script);
    match shell {
        Shell::Bash => generate(clap_complete::Shell::Bash),
        Shell::Zsh => generate(clap_complete::Shell::Zsh),
        Shell::Fish => generate(clap_complete::Shell::Fish),
        Shell::Nushell => clap_complete::generate(Nushell, command, bin, &mut script),
    }
    let mut script = String::from_utf8_lossy(&script).into_owned();
    match shell {
        Shell::Bash => files
            .iter()
            .for_each(|files| bash::with_files(&mut script, files)),
        Shell::Zsh => files
            .iter()
            .for_each(|files| zsh::with_files(&mut script, command, bin, files)),
        Shell::Fish => script += &fish::words(command, bin, files),
        Shell::Nushell => {
            script = nushell::described(&script, command);
            files
                .iter()
                .for_each(|files| nushell::with_files(&mut script, command, files));
        }
    }
    script
}

/// The subcommand at `path` within `command`, and its first word.
pub(crate) fn first_word<'a>(
    command: &'a Command,
    path: &[&str],
) -> Option<(&'a Command, &'a str)> {
    let mut command = command;
    for name in path {
        command = command.find_subcommand(name)?;
    }
    Some((command, command.get_positionals().next()?.get_id().as_str()))
}

#[cfg(test)]
#[path = "tests/completions.rs"]
mod tests;
