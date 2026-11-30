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
