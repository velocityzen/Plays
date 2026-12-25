use block2::RcBlock;
use futures::channel::mpsc::UnboundedSender;
use gpui::App;
use objc2_app_kit::{NSWorkspace, NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification};

/// Tell `told` whether Reduce Motion is on, in System Settings →
/// Accessibility, now and each time that, or another of its settings for
/// the display, changes.
pub fn watch(told: UnboundedSender<bool>, _: &App) {
    let tell = move || {
        let reduced = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
        // Refused once the app no longer listens, as it quits.
        told.unbounded_send(reduced).ok();
    };
    tell();
    let changed = RcBlock::new(move |_| tell());
    // SAFETY: AppKit's name; and `changed` may be called on any thread, as
    // all it holds is a sender. The center keeps what it returns, and so
    // `changed`, for as long as the app runs.
    unsafe {
        NSWorkspace::sharedWorkspace()
            .notificationCenter()
            .addObserverForName_object_queue_usingBlock(
                Some(NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification),
                None,
                None,
                &changed,
            );
    }
}

#[cfg(test)]
#[path = "tests/motion+macos.rs"]
mod tests;
