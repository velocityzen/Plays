//! The command that installs the command line tool (`cli.`) in a folder where
//! a terminal finds it.

use std::fmt;
use std::fs;
use std::io;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;

use gpui::{AnyWindowHandle, App, AppContext as _, ClipboardItem, PromptButton, PromptLevel};
use serde_json::Value;

use crate::api::registry::Spec;
use crate::api::{Error, Source};
use crate::settings::Settings;
use ui::sentence::capitalized;

/// Where the command line goes: on the PATH a terminal has to start with.
const FOLDER: &str = "/usr/local/bin";

#[cfg(test)]
thread_local! {
    /// A folder of a test's own, in place of `FOLDER`.
    static TEST_FOLDER: std::cell::RefCell<Option<PathBuf>> = const {
        std::cell::RefCell::new(None)
    };
    /// What a test does with a command, in place of asking whoever runs it
    /// for a password.
    static TEST_ADMINISTRATOR: std::cell::RefCell<Option<Administrator>> = const {
        std::cell::RefCell::new(None)
    };
}

#[cfg(test)]
type Administrator = Box<dyn Fn(&str) -> Asked>;

/// `FOLDER`, or in a test, the folder it gives.
fn folder() -> PathBuf {
    #[cfg(test)]
    if let Some(folder) = TEST_FOLDER.with_borrow(Clone::clone) {
        return folder;
    }
    PathBuf::from(FOLDER)
}

/// The command that installs the command line tool.
pub const COMMANDS: &[Spec] = &[Spec::app_with(
    "cli.install",
    "Install Command Line Tool",
    "Link plays into /usr/local/bin, so that a terminal can run it. Then you can open files, run \
     commands and hear what changes.",
    &[],
    |args, cx| {
        let installed = install();
        let result = match &installed {
            Ok(link) => Ok(Value::from(link.display().to_string())),
            Err(cant) => Err(Error::failed(cant.to_string())),
        };
        tell(args.source, installed, cx);
        result
    },
)
.keywords(&["terminal", "shell", "path", "command line"])
// Elsewhere, Plays is installed where the system keeps programs.
.only_if(|| cfg!(target_os = "macos"))
.returns("The path of the link.")];

/// Why the command line can't be linked.
#[derive(Clone, Debug, PartialEq)]
enum Cant {
    /// Plays can't find itself.
    Lost(String),
    /// Something that isn't a link is where the link goes.
    Taken(PathBuf),
    /// Plays isn't let to make the link.
    Denied(Denied),
}

/// The link to `program` that Plays can't make at `link`, `why`; an
/// administrator can, making its folder too if it's `folder_missing`.
#[derive(Clone, Debug, PartialEq)]
struct Denied {
    program: PathBuf,
    link: PathBuf,
    folder_missing: bool,
    why: String,
}

impl Denied {
    /// `program` can't be linked at `link`, `why`.
    fn new(program: &Path, link: &Path, why: String) -> Self {
        Self {
            program: program.to_owned(),
            link: link.to_owned(),
            folder_missing: link.parent().is_some_and(|folder| !folder.is_dir()),
            why,
        }
    }

    /// What makes the link from a terminal, asking for the password there.
    fn typed(&self) -> String {
        self.command("sudo ")
    }

    /// What makes the link, `sudo` before each program it runs: nothing,
    /// where an administrator runs it.
    fn command(&self, sudo: &str) -> String {
        let link_it = format!(
            "{sudo}ln -sf {} {}",
            quoted(&self.program),
            quoted(&self.link)
        );
        match self.link.parent().filter(|_| self.folder_missing) {
            Some(folder) => format!("{sudo}mkdir -p {} && {link_it}", quoted(folder)),
            None => link_it,
        }
    }

    /// Make the link as an administrator, once macOS has asked for the
    /// password. None if the user won't give one. Not for the main thread:
    /// it waits for the user.
    fn install(&self) -> Option<Result<PathBuf, Cant>> {
        let why = match as_administrator(&self.command("")) {
            Asked::Ran => match fs::read_link(&self.link) {
                Ok(to) if to == self.program => return Some(Ok(self.link.clone())),
                Ok(to) => format!("it's a link to {}", to.display()),
                Err(err) => err.to_string(),
            },
            Asked::Canceled => return None,
            Asked::Failed(why) => why,
        };
        let denied = Self::new(&self.program, &self.link, why);
        Some(Err(Cant::Denied(denied)))
    }
}

/// `path` as a shell reads it whole and as it is: in single quotes, each
/// one in it closing them, escaped, and opening them again.
fn quoted(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', r"'\''"))
}

impl fmt::Display for Cant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Lost(why) => write!(f, "can't find Plays itself: {why}"),
            Self::Taken(link) => write!(
                f,
                "{} is there already, and isn't a link: move it away first",
                link.display()
            ),
            Self::Denied(denied) => write!(
                f,
                "can't link {}: {}. In a terminal: {}",
                denied.link.display(),
                denied.why,
                denied.typed()
            ),
        }
    }
}

/// Link Plays, this program, into `FOLDER`.
fn install() -> Result<PathBuf, Cant> {
    let program = std::env::current_exe()
        .and_then(|path| path.canonicalize())
        .map_err(|err| Cant::Lost(err.to_string()))?;
    link(&program, &folder())
}

/// Link `program` into `folder` as `plays`, in place of a link there but
/// of nothing else; if `folder` can't be written to, say what to type in
/// a terminal instead.
fn link(program: &Path, folder: &Path) -> Result<PathBuf, Cant> {
    let link = folder.join("plays");
    match fs::symlink_metadata(&link) {
        Ok(found) if !found.is_symlink() => return Err(Cant::Taken(link)),
        Ok(_) => {}
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(denied(program, &link, &err)),
    }
    // Made beside it and moved over it, so a link there stays until the
    // new one replaces it.
    let made = folder.join(format!(".plays-{}", std::process::id()));
    fs::remove_file(&made).ok();
    symlink(program, &made).map_err(|err| denied(program, &link, &err))?;
    if let Err(err) = fs::rename(&made, &link) {
        fs::remove_file(&made).ok();
        return Err(denied(program, &link, &err));
    }
    Ok(link)
}

/// `link` can't be made, as `err` says.
fn denied(program: &Path, link: &Path, err: &io::Error) -> Cant {
    Cant::Denied(Denied::new(program, link, err.to_string()))
}

/// What came of asking for an administrator's password to run a command.
#[derive(Clone, Debug, PartialEq)]
enum Asked {
    /// It was given, and the command ran.
    Ran,
    /// The user wouldn't give it.
    Canceled,
    /// The command didn't run, or failed: why.
    Failed(String),
}

/// Runs a command as an administrator, once macOS has asked for the
/// password, showing `reason`; then says which of `Asked` it came to.
const AS_ADMINISTRATOR: &str = r#"
on run {command, reason}
    try
        do shell script command with prompt reason with administrator privileges
    on error why number code
        if code is -128 then return "canceled"
        return "failed " & why
    end try
    return "ran"
end run
"#;

/// Run `command` as an administrator. macOS asks for the password, which
/// Plays never sees.
fn as_administrator(command: &str) -> Asked {
    // Never past this in a test, which would ask whoever runs it.
    #[cfg(test)]
    if let Some(asked) = TEST_ADMINISTRATOR.with_borrow(|administrator| {
        let administrator = administrator.as_ref().expect("a test's own administrator");
        Some(administrator(command))
    }) {
        return asked;
    }
    let reason = "Plays wants to link plays into /usr/local/bin, so that a terminal can run it.";
    run_script(AS_ADMINISTRATOR, command, reason)
}

/// Run `script`, which is `AS_ADMINISTRATOR`, or in a test one that ends
/// as it does.
fn run_script(script: &str, command: &str, reason: &str) -> Asked {
    let output = match Command::new("/usr/bin/osascript")
        .args(["-e", script, command, reason])
        .output()
    {
        Ok(output) => output,
        Err(err) => return Asked::Failed(format!("can't ask for the password: {err}")),
    };
    let said = String::from_utf8_lossy(&output.stdout);
    match said.trim() {
        "ran" => Asked::Ran,
        "canceled" => Asked::Canceled,
        said => {
            let wrong = String::from_utf8_lossy(&output.stderr);
            let why = said.strip_prefix("failed ").unwrap_or(wrong.trim());
            Asked::Failed(why.trim_end_matches('.').to_owned())
        }
    }
}

/// Say in an alert, over the window in front, what installing came to:
/// where the link is, or why there's none; or, where it takes an
/// administrator, offer to ask for the password. Not when a command line
/// ran it, which prints it.
fn tell(source: Source, installed: Result<PathBuf, Cant>, cx: &mut App) {
    if source == Source::Cli {
        return;
    }
    let Some(window) = cx
        .active_window()
        .or_else(|| cx.windows().into_iter().next())
    else {
        return;
    };
    match installed {
        Err(Cant::Denied(denied)) => offer(window, denied, cx),
        installed => say(window, &installed, cx),
    }
}

/// Say what has to be done to make the link that Plays isn't let to, and
/// do it once the user enters a password, or copy it for a terminal.
fn offer(window: AnyWindowHandle, denied: Denied, cx: &mut App) {
    let command = denied.typed();
    let folder = denied.link.parent().unwrap_or(&denied.link);
    let detail = format!(
        "Only an administrator can change {}. Enter the password and Plays makes the link,          or make it yourself in a terminal:\n\n{command}",
        folder.display()
    );
    let buttons = vec![
        PromptButton::ok("Enter Password…"),
        PromptButton::new("Copy Command"),
        PromptButton::cancel("Cancel"),
    ];
    let message = "Installing the command line tool takes an administrator's password";
    alert(
        window,
        (PromptLevel::Info, message, detail),
        buttons,
        cx,
        move |answer, cx| match answer {
            0 => {
                let installing = cx.background_spawn(async move { denied.install() });
                cx.spawn(async move |cx| {
                    if let Some(installed) = installing.await {
                        cx.update(|cx| say(window, &installed, cx)).ok();
                    }
                })
                .detach();
            }
            1 => cx.write_to_clipboard(ClipboardItem::new_string(command)),
            _ => {}
        },
    );
}

/// Say where the link is, or why there's none, with the command that makes
/// it, if one does, to copy.
fn say(window: AnyWindowHandle, installed: &Result<PathBuf, Cant>, cx: &mut App) {
    let ok = PromptButton::ok("OK");
    match installed {
        Ok(link) => {
            let mut detail = format!("A terminal runs it as plays, from {}.", link.display());
            if !cx.global::<Settings>().command_line_control {
                detail.push_str(
                    " For it to run commands and hear what changes, turn on Allow \
                     control from the command line in Settings → Command Line.",
                );
            }
            let message = "The command line tool is installed";
            let says = (PromptLevel::Info, message, detail);
            alert(window, says, vec![ok], cx, |_, _| {});
        }
        Err(Cant::Denied(denied)) => {
            let command = denied.typed();
            let detail = format!(
                "Plays can't link {}: {}. In a terminal, this makes the link, \
                 asking for your password:\n\n{command}",
                denied.link.display(),
                denied.why
            );
            let says = (PromptLevel::Warning, CANT_INSTALL, detail);
            let buttons = vec![PromptButton::new("Copy Command"), ok];
            alert(window, says, buttons, cx, |answer, cx| {
                if answer == 0 {
                    cx.write_to_clipboard(ClipboardItem::new_string(command));
                }
            });
        }
        Err(cant) => {
            let detail = format!("{}.", capitalized(&cant.to_string()));
            let says = (PromptLevel::Warning, CANT_INSTALL, detail);
            alert(window, says, vec![ok], cx, |_, _| {});
        }
    }
}

const CANT_INSTALL: &str = "The command line tool can't be installed";

/// Show an alert over `window`, or if it has closed, over another; then do
/// what `answered` does for the button chosen, by its place in `buttons`.
fn alert(
    window: AnyWindowHandle,
    (level, message, detail): (PromptLevel, &'static str, String),
    buttons: Vec<PromptButton>,
    cx: &mut App,
    answered: impl FnOnce(usize, &mut App) + 'static,
) {
    // Once the window is free: it may be the one updating now.
    cx.defer(move |cx| {
        let windows = cx.windows();
        let open = windows.iter().find(|open| **open == window);
        let Some(window) = open.or(windows.first()) else {
            return;
        };
        let shown = window.update(cx, |_, window, cx| {
            window.prompt(level, message, Some(&detail), &buttons[..], cx)
        });
        let Ok(answer) = shown else {
            return;
        };
        cx.spawn(async move |cx| {
            if let Ok(answer) = answer.await {
                cx.update(|cx| answered(answer, cx)).ok();
            }
        })
        .detach();
    });
}

#[cfg(test)]
#[path = "tests/cli.rs"]
mod tests;
