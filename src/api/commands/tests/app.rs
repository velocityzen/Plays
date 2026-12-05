use gpui::TestAppContext;

use crate::api::{self, Invocation};
use crate::app::about::{REPOSITORY, SPONSORS};
use crate::testing;

#[gpui::test]
fn sponsor_plays_and_plays_on_github_open_their_pages(cx: &mut TestAppContext) {
    let (_, cx) = testing::start(cx);
    for (command, page) in [
        ("app.sponsor", SPONSORS),
        ("app.open_repository", REPOSITORY),
    ] {
        let ran = TestAppContext::update(&cx, |cx| api::run(Invocation::new(command), cx));
        cx.run_until_parked();
        assert!(ran.is_ok(), "{command}: {ran:?}");
        assert_eq!(cx.opened_url().as_deref(), Some(page), "{command}");
    }
}
