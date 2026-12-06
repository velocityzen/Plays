use super::*;
use crate::api::events::{BLOCK_PANELS, WINDOW_PANELS};

#[test]
fn switching_every_panel_tells_each_ones_events_in_each_scope() {
    let hidden: [&str; 6] = panels_told(&["first"], &[&BLOCK_PANELS], Switch::Off);
    assert_eq!(
        hidden,
        [
            "first",
            "block.ui.off",
            "block.controls.off",
            "block.top_bar.off",
            "block.track_switcher.off",
            "block.notes.off",
        ]
    );
    let shown: [&str; 5] = panels_told(&[], &[&BLOCK_PANELS], Switch::On);
    assert_eq!(shown[4], "block.notes.on");
    let switched: [&str; 20] = panels_told(&[], &[&WINDOW_PANELS, &BLOCK_PANELS], Switch::Toggle);
    assert_eq!(
        switched[..4],
        [
            "window.ui.on",
            "window.ui.off",
            "window.controls.on",
            "window.controls.off",
        ]
    );
    assert_eq!(switched[10..12], ["block.ui.on", "block.ui.off"]);
}
