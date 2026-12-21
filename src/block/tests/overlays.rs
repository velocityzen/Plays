use std::time::Duration;

use super::*;
use crate::block::block::osd::{ReelRow, Roll};
use ui::theme::motion::{OSD_DURATION, REEL_DURATION};

fn reel() -> Reel {
    let rows = ["English", "French"].map(ReelRow::named).into();
    Reel::round(rows, 1, Roll::Forward)
}

fn text(overlays: &Overlays) -> Option<String> {
    match overlays.showing() {
        Some((Osd::Text(text), _)) => Some(text.to_string()),
        _ => None,
    }
}

fn reels(overlays: &Overlays) -> bool {
    matches!(overlays.showing(), Some((Osd::Reel(_), _)))
}

/// Notes and the switcher hidden, the rest shown.
fn quiet() -> OverVideo {
    OverVideo {
        notes: false,
        track_switcher: false,
        ..OverVideo::default()
    }
}

#[test]
fn shows_the_panels_it_is_told_to() {
    let mut overlays = Overlays::new(OverVideo::default());
    assert_eq!(overlays.panels(), OverVideo::default());
    assert!(overlays.showing().is_none());
    overlays.show_panels(quiet());
    assert_eq!(overlays.panels(), quiet());
}

#[test]
fn notes_on_changes_and_reels_show_only_while_their_panels_do() {
    let now = Instant::now();
    let mut overlays = Overlays::new(OverVideo::default());
    assert!(overlays.note_change("Volume 50%".into(), now));
    assert_eq!(text(&overlays).as_deref(), Some("Volume 50%"));
    assert!(overlays.roll(reel(), now));
    assert!(reels(&overlays), "in the note's place");

    let mut hidden = Overlays::new(quiet());
    assert!(!hidden.note_change("Volume 50%".into(), now));
    assert!(!hidden.roll(reel(), now));
    assert!(hidden.showing().is_none());
    // What's wrong shows whatever the panels.
    hidden.note("No next file in its folder".into(), now);
    assert_eq!(text(&hidden).as_deref(), Some("No next file in its folder"));
    // And stays, as a reel can't show in its place.
    assert!(!hidden.roll(reel(), now));
    assert_eq!(text(&hidden).as_deref(), Some("No next file in its folder"));
}

#[test]
fn a_note_goes_once_it_has_shown_as_long_as_it_lasts() {
    let shown = Instant::now();
    let mut overlays = Overlays::new(OverVideo::default());
    overlays.note("Muted".into(), shown);
    overlays.let_go_of_shown(shown + OSD_DURATION);
    assert!(text(&overlays).is_some(), "not before");
    overlays.let_go_of_shown(shown + OSD_DURATION + Duration::from_millis(1));
    assert!(overlays.showing().is_none());

    // A reel shows longer, as it rolls.
    assert!(REEL_DURATION > OSD_DURATION);
    overlays.roll(reel(), shown);
    overlays.let_go_of_shown(shown + OSD_DURATION + Duration::from_millis(1));
    assert!(reels(&overlays));
    overlays.let_go_of_shown(shown + REEL_DURATION + Duration::from_millis(1));
    assert!(overlays.showing().is_none());
}

#[test]
fn a_note_goes_as_another_file_opens() {
    let mut overlays = Overlays::new(OverVideo::default());
    overlays.note("Speed 2×".into(), Instant::now());
    overlays.opened();
    assert!(overlays.showing().is_none());
    assert_eq!(overlays.panels(), OverVideo::default(), "the panels stay");
}
