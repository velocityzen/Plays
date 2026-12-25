//! Reading Reduce Motion, whichever way it's set on the Mac running this.

use futures::channel::mpsc;
use gpui::TestAppContext;
use objc2_app_kit::{NSWorkspace, NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification};

use super::watch;

/// It's told as it's first watched, then each time macOS says a setting
/// for the display changed; and with no one listening, macOS saying so
/// does nothing.
#[gpui::test]
fn it_is_told_at_first_and_as_macos_says_it_changed(cx: &mut TestAppContext) {
    let workspace = NSWorkspace::sharedWorkspace();
    let set = workspace.accessibilityDisplayShouldReduceMotion();
    let (told, mut changes) = mpsc::unbounded();
    cx.update(|cx| watch(told, cx));
    assert_eq!(changes.try_recv().ok(), Some(set), "at first");
    assert!(changes.try_recv().is_err(), "then nothing");

    let changed = || {
        // SAFETY: AppKit's name, and no object, as AppKit posts it.
        unsafe {
            workspace.notificationCenter().postNotificationName_object(
                NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification,
                None,
            );
        }
    };
    changed();
    assert_eq!(changes.try_recv().ok(), Some(set), "as it changed");
    drop(changes);
    changed();
}
