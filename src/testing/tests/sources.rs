use crate::testing::sources::named;

#[test]
fn what_crate_paths_name_is_read_whole_and_in_groups() {
    assert_eq!(named("use crate::settings::Settings;"), ["settings"]);
    assert_eq!(
        named("use crate::{api, block::{self, Block}, ui::theme};"),
        ["api", "block", "ui"]
    );
    assert_eq!(named("crate::ui::theme::Theme::get(window, cx)"), ["ui"]);
    assert!(named("use super::theme;").is_empty());
}
