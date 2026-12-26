use super::*;

#[gpui::test]
fn installing_says_so_in_an_alert_unless_a_command_line_ran_it(cx: &mut TestAppContext) {
    use crate::api::{self, Invocation};

    let (_, mut cx) = testing::start(cx);
    let folder = folder("installed");
    TEST_FOLDER.set(Some(folder.to_path_buf()));
    let program = std::env::current_exe().unwrap().canonicalize().unwrap();
    let link = folder.join("plays").display().to_string();
    let install = |source, cx: &mut TestAppContext| {
        let invocation = Invocation::new("cli.install").from(source);
        let ran = TestAppContext::update(cx, |cx| api::run(invocation, cx));
        cx.run_until_parked();
        ran
    };

    assert_eq!(install(Source::Cli, &mut cx), Ok(Value::from(link.clone())));
    assert_eq!(fs::read_link(folder.join("plays")).unwrap(), program);
    assert!(!cx.has_pending_prompt(), "the terminal says it");
    assert_eq!(install(Source::Action, &mut cx), Ok(Value::from(link)));
    let (message, _) = cx.pending_prompt().expect("an alert, from the menu");
    assert_eq!(message, "The command line tool is installed");
    cx.simulate_prompt_answer("OK");
    TEST_FOLDER.set(None);
}

/// `AS_ADMINISTRATOR`, `runs` in place of what it runs its command with,
/// so that no password is asked for.
fn script(runs: &str) -> String {
    let asks = "do shell script command with prompt reason with administrator privileges";
    assert_eq!(AS_ADMINISTRATOR.matches(asks).count(), 1);
    AS_ADMINISTRATOR.replace(asks, runs)
}

#[test]
fn the_script_runs_the_command_as_it_is_and_says_what_came_of_it() {
    let folder = folder("script");
    let program = Path::new("/Applications/Bob's \"Apps\" \\ $(echo ran)/plays");
    let link = folder.join("Bob's bin/plays");
    let denied = Denied::new(program, &link, String::new());
    let runs = script("do shell script command");
    assert_eq!(run_script(&runs, &denied.command(""), "why"), Asked::Ran);
    assert_eq!(fs::read_link(&link).unwrap(), program);

    let failed = "echo 'Read-only file system.' >&2; exit 1";
    assert_eq!(
        run_script(&runs, failed, "why"),
        Asked::Failed("Read-only file system".into())
    );
}

#[test]
fn the_script_tells_a_password_not_given_from_a_failure() {
    let canceled = script("error \"User canceled.\" number -128");
    assert_eq!(run_script(&canceled, "true", "why"), Asked::Canceled);
    let wrong = script("error \"The password was incorrect.\" number -60007");
    assert_eq!(
        run_script(&wrong, "true", "why"),
        Asked::Failed("The password was incorrect".into())
    );
    // A script that can't be read says so where it says what's wrong.
    match run_script("on run {", "true", "why") {
        Asked::Failed(why) => assert!(why.contains("error"), "{why}"),
        other => panic!("{other:?}"),
    }
}

/// The script as it is, privileges and all, is one that AppleScript can
/// read: compiled, not run, as running it asks for a password.
#[test]
fn the_script_that_asks_for_the_password_compiles() {
    let folder = folder("compiled");
    let compiled = Command::new("/usr/bin/osacompile")
        .arg("-o")
        .arg(folder.join("script.scpt"))
        .args(["-e", AS_ADMINISTRATOR])
        .output()
        .unwrap();
    let wrong = String::from_utf8_lossy(&compiled.stderr);
    assert!(compiled.status.success(), "{wrong}");
}
