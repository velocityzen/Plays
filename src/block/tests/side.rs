use gpui::{Empty, WindowId};

use super::*;

fn window(id: u64) -> WindowHandle<Empty> {
    WindowHandle::new(WindowId::from(id))
}

#[test]
fn the_one_opened_is_open_till_it_closes() {
    let mut side = Side::new();
    assert!(!side.is_open() && side.open().is_none());
    side.opened(window(1));
    assert_eq!(side.open(), Some(window(1)));
    assert!(side.closed(window(1)));
    assert!(!side.is_open());
    assert!(!side.closed(window(1)), "closed once");
}

#[test]
fn one_closed_after_another_took_its_place_leaves_that_one_open() {
    let mut side = Side::new();
    side.opened(window(1));
    side.opened(window(2));
    assert!(!side.closed(window(1)), "not the one open");
    assert_eq!(side.open(), Some(window(2)));
    assert!(side.closed(window(2)));
    assert!(side.open().is_none());
}

#[test]
fn its_title_bar_is_see_through_on_macos_with_the_traffic_lights_over_its_top() {
    let titlebar = titlebar("Playlist — clip.mp4".into());
    assert_eq!(titlebar.title, Some("Playlist — clip.mp4".into()));
    let mac = cfg!(target_os = "macos");
    assert_eq!(titlebar.appears_transparent, mac);
    assert_eq!(
        titlebar.traffic_light_position,
        mac.then_some(TRAFFIC_LIGHTS)
    );
}
