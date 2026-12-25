//! What the desktop's settings say of motion.

use super::reduces;

/// Either setting reduces motion, whatever the other says.
#[test]
fn either_setting_reduces_motion() {
    assert!(reduces(Some(1), None), "KDE's");
    assert!(reduces(Some(1), Some(true)), "GNOME's Reduced Motion alone");
    assert!(reduces(None, Some(false)), "GTK's");
    assert!(reduces(Some(0), Some(false)), "GNOME's animations alone");
}

/// With none set, or none the desktop has, or a number of no meaning yet,
/// the UI moves.
#[test]
fn with_neither_set_the_ui_moves() {
    assert!(!reduces(None, None), "a desktop with neither");
    assert!(!reduces(Some(0), Some(true)));
    assert!(!reduces(Some(0), None));
    assert!(!reduces(None, Some(true)));
    assert!(!reduces(Some(2), None), "a number the portal may add");
}
