use std::os::unix::fs::PermissionsExt;

use gpui::TestAppContext;

use super::*;
use crate::files::permissions_hold_here;
use crate::settings::{Save, Settings};
use crate::testing;

#[cfg(target_os = "macos")]
#[path = "cli+macos.rs"]
mod macos;

/// A folder of the test's own, empty, removed as the test ends, pass
/// or fail, even shut.
struct Folder(PathBuf);

impl std::ops::Deref for Folder {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        fs::set_permissions(&self.0, fs::Permissions::from_mode(0o700)).ok();
        fs::remove_dir_all(&self.0).ok();
    }
}

fn folder(name: &str) -> Folder {
    let folder = std::env::temp_dir()
        .join("plays-tests")
        .join(format!("cli-{name}-{}", std::process::id()));
    fs::remove_dir_all(&folder).ok();
    fs::create_dir_all(&folder).unwrap();
    Folder(folder)
}

#[test]
fn plays_is_linked_where_a_terminal_finds_it() {
    let folder = folder("link");
    let program = Path::new("/Applications/Plays.app/Contents/MacOS/plays");
    let link = link(program, &folder).unwrap();
    assert_eq!(link, folder.join("plays"));
    assert_eq!(fs::read_link(&link).unwrap(), program);

    let moved = Path::new("/Users/me/Applications/Plays.app/Contents/MacOS/plays");
    link_again(moved, &folder);
    let names: Vec<_> = fs::read_dir(&*folder)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, ["plays"], "nothing left beside it");
}

/// Link `program` where a link is already, which it replaces.
fn link_again(program: &Path, folder: &Path) {
    let link = link(program, folder).unwrap();
    assert_eq!(fs::read_link(link).unwrap(), program, "the link replaced");
}

#[test]
fn a_tests_folder_is_removed_as_it_ends() {
    let shut = folder("gone");
    let path = shut.to_path_buf();
    fs::write(path.join("plays"), "").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o500)).unwrap();
    drop(shut);
    assert!(!path.exists(), "{} is left", path.display());
}

#[test]
fn what_isnt_a_link_is_left_there() {
    let folder = folder("file");
    fs::write(folder.join("plays"), "another program").unwrap();
    let err = link(Path::new("/Applications/Plays.app/plays"), &folder).unwrap_err();
    assert!(err.to_string().contains("isn't a link"), "{err}");
    assert_eq!(
        fs::read_to_string(folder.join("plays")).unwrap(),
        "another program"
    );
}

#[test]
fn a_folder_that_isnt_there_is_made_too() {
    let folder = folder("missing");
    let missing = folder.join("bin");
    let program = Path::new("/Applications/Plays.app/Contents/MacOS/plays");
    assert_eq!(
        link_denied(program, &missing).typed(),
        format!(
            "sudo mkdir -p '{}' && sudo ln -sf '{}' '{}'",
            missing.display(),
            program.display(),
            missing.join("plays").display()
        )
    );
    assert!(!missing.exists(), "made by whoever types it, not by Plays");
}

/// Why `program` isn't linked into `folder`, which Plays isn't let to do.
fn link_denied(program: &Path, folder: &Path) -> Denied {
    match link(program, folder) {
        Err(Cant::Denied(denied)) => denied,
        other => panic!("not denied: {other:?}"),
    }
}

/// Each path in the command typed is read by the shell as it is, quotes
/// and all, and nothing in one runs.
#[test]
fn the_command_typed_keeps_each_path_whole() {
    for program in [
        "/Applications/Bob's Apps/Plays.app/Contents/MacOS/plays",
        "/Users/me/x'$(echo ran)'/plays",
    ] {
        let denied = Denied {
            program: program.into(),
            link: "/usr/local/my bin/plays".into(),
            folder_missing: true,
            why: String::new(),
        };
        // As a shell reads it, printing each path in place of using it.
        let printed = denied
            .typed()
            .replace("sudo mkdir -p", "printf '%s\\n'")
            .replace("sudo ln -sf", "printf '%s\\n'");
        let out = std::process::Command::new("sh")
            .args(["-c", &printed])
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8(out.stdout).unwrap(),
            format!("/usr/local/my bin\n{program}\n/usr/local/my bin/plays\n"),
            "{printed}"
        );
    }
}

fn denied() -> Denied {
    Denied {
        program: "/Applications/Plays.app/Contents/MacOS/plays".into(),
        link: "/usr/local/bin/plays".into(),
        folder_missing: false,
        why: "Permission denied (os error 13)".into(),
    }
}

#[gpui::test]
fn says_what_it_did_in_an_alert_unless_a_command_line_ran_it(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let link = PathBuf::from("/usr/local/bin/plays");
    for installed in [Ok(link.clone()), Err(Cant::Denied(denied()))] {
        cx.update(|_, cx| tell(Source::Cli, installed, cx));
        cx.run_until_parked();
        assert!(!cx.has_pending_prompt(), "the terminal says it");
    }

    cx.update(|_, cx| tell(Source::Action, Ok(link.clone()), cx));
    cx.run_until_parked();
    let (message, detail) = cx.pending_prompt().expect("an alert");
    assert_eq!(message, "The command line tool is installed");
    assert!(
        detail.starts_with("A terminal runs it as plays, from /usr/local/bin/plays.")
            && detail.ends_with(
                "turn on Allow control from the command line in Settings → Command Line."
            ),
        "{detail}"
    );
    cx.simulate_prompt_answer("OK");

    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.command_line_control = true));
    cx.update(|_, cx| tell(Source::Palette, Ok(link), cx));
    cx.run_until_parked();
    let (_, detail) = cx.pending_prompt().expect("an alert");
    assert_eq!(
        detail, "A terminal runs it as plays, from /usr/local/bin/plays.",
        "control is on already"
    );
    cx.simulate_prompt_answer("OK");
}

const NEEDS_PASSWORD: &str = "Installing the command line tool takes an administrator's password";

/// Have `administrator` answer in place of macOS asking for a password,
/// until dropped.
struct Password;

impl Password {
    fn answered(administrator: impl Fn(&str) -> Asked + 'static) -> Self {
        TEST_ADMINISTRATOR.set(Some(Box::new(administrator)));
        Self
    }
}

impl Drop for Password {
    fn drop(&mut self) {
        TEST_ADMINISTRATOR.set(None);
    }
}

/// Run `command` as an administrator's shell does.
fn run(command: &str) -> Asked {
    let ran = Command::new("sh").args(["-c", command]).status().unwrap();
    assert!(ran.success(), "{command}");
    Asked::Ran
}

/// The alert that says what installing came to, or asks.
fn alert_shown(cx: &mut gpui::VisualTestContext) -> (String, String) {
    cx.run_until_parked();
    cx.pending_prompt().expect("an alert")
}

/// The alert's button `button` clicked, and what follows it done.
fn click(button: &str, cx: &mut gpui::VisualTestContext) {
    cx.simulate_prompt_answer(button);
    cx.run_until_parked();
}

fn copied(cx: &mut gpui::VisualTestContext) -> Option<String> {
    cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
}

#[gpui::test]
fn a_password_entered_installs_it_where_plays_cant(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let folder = folder("password");
    // Quoted in the command, which an administrator's shell runs.
    let missing = folder.join("Bob's bin");
    let program = Path::new("/Applications/Bob's Apps/Plays.app/Contents/MacOS/plays");
    let _password = Password::answered(run);

    let denied = link_denied(program, &missing);
    cx.update(|_, cx| tell(Source::Ui, Err(Cant::Denied(denied.clone())), cx));
    let (message, detail) = alert_shown(&mut cx);
    assert_eq!(message, NEEDS_PASSWORD);
    assert!(
        detail.contains(&missing.display().to_string()) && detail.ends_with(&denied.typed()),
        "{detail}"
    );
    assert!(!missing.exists(), "nothing done before it's asked for");

    click("Enter Password…", &mut cx);
    let (message, _) = alert_shown(&mut cx);
    assert_eq!(message, "The command line tool is installed");
    assert_eq!(fs::read_link(missing.join("plays")).unwrap(), program);
    click("OK", &mut cx);
    assert!(!cx.has_pending_prompt(), "said once");
}

#[gpui::test]
fn no_password_given_changes_and_says_nothing(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let offer = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| tell(Source::Ui, Err(Cant::Denied(denied())), cx));
        assert_eq!(alert_shown(cx).0, NEEDS_PASSWORD);
    };

    // Nothing answers for macOS here, so asking it would fail the test.
    offer(&mut cx);
    click("Cancel", &mut cx);
    assert!(!cx.has_pending_prompt());
    assert_eq!(copied(&mut cx), None);

    let _password = Password::answered(|_| Asked::Canceled);
    offer(&mut cx);
    click("Enter Password…", &mut cx);
    assert!(!cx.has_pending_prompt(), "the user knows");
}

#[gpui::test]
fn a_command_that_fails_as_an_administrator_says_why(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let folder = folder("failed");
    let program = Path::new("/Applications/Plays.app/Contents/MacOS/plays");
    let denied = link_denied(program, &folder.join("bin"));
    let wrong = "The administrator user name or password was incorrect";
    for (asked, why) in [
        (Asked::Failed(wrong.into()), wrong),
        // It said it ran, and left no link.
        (Asked::Ran, "No such file or directory"),
    ] {
        let _password = Password::answered(move |_| asked.clone());
        cx.update(|_, cx| tell(Source::Ui, Err(Cant::Denied(denied.clone())), cx));
        assert_eq!(alert_shown(&mut cx).0, NEEDS_PASSWORD);
        click("Enter Password…", &mut cx);
        let (message, detail) = alert_shown(&mut cx);
        assert_eq!(message, "The command line tool can't be installed");
        assert!(
            detail.contains(why) && detail.ends_with(&denied.typed()),
            "{detail}"
        );
        click("Copy Command", &mut cx);
        assert_eq!(copied(&mut cx), Some(denied.typed()));
        cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string(String::new())));
    }
}

#[test]
fn a_link_to_something_else_isnt_taken_for_installed() {
    let folder = folder("elsewhere");
    let denied = link_denied(Path::new("/new/plays"), &folder.join("bin"));
    let _password = Password::answered(|command| run(&command.replace("/new/", "/old/")));
    match denied.install() {
        Some(Err(Cant::Denied(denied))) => {
            assert_eq!(denied.why, "it's a link to /old/plays");
            assert!(!denied.folder_missing, "made by now");
        }
        other => panic!("{other:?}"),
    }
}

#[gpui::test]
fn an_alert_copies_the_command_that_installs_it_where_plays_cant(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    cx.update(|_, cx| tell(Source::Ui, Err(Cant::Denied(denied())), cx));
    let (message, detail) = alert_shown(&mut cx);
    assert_eq!(message, NEEDS_PASSWORD);
    assert!(detail.ends_with(&denied().typed()), "{detail}");
    click("Copy Command", &mut cx);
    assert_eq!(copied(&mut cx), Some(denied().typed()));
    assert!(!cx.has_pending_prompt());
}

#[gpui::test]
fn no_password_is_asked_for_where_something_else_is(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let taken = Cant::Taken("/usr/local/bin/plays".into());
    cx.update(|_, cx| tell(Source::Ui, Err(taken), cx));
    let (message, detail) = alert_shown(&mut cx);
    assert_eq!(message, "The command line tool can't be installed");
    assert!(
        detail.contains("isn't a link") && !detail.contains("sudo"),
        "{detail}"
    );
    click("OK", &mut cx);
    assert!(!cx.has_pending_prompt());
}

#[test]
fn a_folder_it_cant_write_to_says_what_to_type_instead() {
    if !permissions_hold_here() {
        return;
    }
    let folder = folder("shut");
    fs::set_permissions(&*folder, fs::Permissions::from_mode(0o500)).unwrap();
    let program = Path::new("/Applications/Plays.app/Contents/MacOS/plays");
    let err = link(program, &folder).unwrap_err().to_string();
    let typed = format!(
        "sudo ln -sf '{}' '{}'",
        program.display(),
        folder.join("plays").display()
    );
    assert!(
        err.contains("ermission denied") && err.ends_with(&typed),
        "{err}"
    );
}
