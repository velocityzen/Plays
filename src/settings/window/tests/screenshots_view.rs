use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;

use gpui::{TestAppContext, VisualTestContext};

use crate::settings::Settings;
use crate::testing::{self, click, find, open_settings, shows};

/// The folder picked in the dialog is the one kept, whatever it's called,
/// until Pictures is.
#[gpui::test]
fn the_folder_picked_is_where_screenshots_go(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let folder = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| cx.global::<Settings>().screenshots.folder.clone())
    };
    click(&mut settings, "pane-Screenshots");
    find(&mut settings, "screenshot-folder-choose");
    for name in [&b"/gone/a b"[..], b"/gone/shots\xff"] {
        let picked = PathBuf::from(OsStr::from_bytes(name));
        click(&mut settings, "screenshot-folder-choose");
        settings.simulate_paths_selection(|options| {
            assert!(options.directories && !options.files);
            Some(vec![picked.clone()])
        });
        settings.run_until_parked();
        assert_eq!(folder(&mut settings), Some(picked));
    }

    // Picking none leaves it.
    click(&mut settings, "screenshot-folder-choose");
    settings.simulate_paths_selection(|_| None);
    settings.run_until_parked();
    assert!(folder(&mut settings).is_some());

    click(&mut settings, "screenshot-folder-default");
    assert_eq!(folder(&mut settings), None);
    assert!(!shows(&mut settings, "screenshot-folder-default"));
}
