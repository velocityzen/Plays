use super::*;
use crate::{Action, AssetSource, Empty, MenuItem, Result, SharedString, TestAppContext};
use std::{borrow::Cow, cell::Cell, rc::Rc};

actions!(status_item_test, [Play, Pause]);

/// An icon whose left half is covered.
struct Half;

impl AssetSource for Half {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2 2"><path d="M0 0h1v2H0z" fill="#fff"/></svg>"##;
        Ok((path == "half.svg").then(|| Cow::Borrowed(svg.as_bytes())))
    }

    fn list(&self, _: &str) -> Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

fn item(icon: &'static str, name: &'static str, action: impl Action) -> StatusItem {
    StatusItem {
        icon: icon.into(),
        name: "Player".into(),
        items: vec![MenuItem::action(name, action)],
    }
}

/// The name of the first item in the status item's menu, as it shows.
fn shown(cx: &TestAppContext) -> Option<SharedString> {
    match cx.status_item()?.items.into_iter().next()? {
        MenuItem::Action { name, .. } => Some(name),
        _ => None,
    }
}

#[crate::test]
fn a_status_item_shows_as_its_set_till_its_set_to_none(cx: &mut TestAppContext) {
    assert_eq!(shown(cx), None, "none to start with");
    cx.update(|cx| cx.set_status_item(Some(item("half.svg", "Play", Play))));
    assert_eq!(shown(cx).unwrap(), "Play");
    cx.update(|cx| cx.set_status_item(Some(item("half.svg", "Pause", Pause))));
    assert_eq!(shown(cx).unwrap(), "Pause");
    cx.update(|cx| cx.set_status_item(None));
    assert_eq!(shown(cx), None);
}

/// Changed as its menu is open, the menu stays as it is, and the last it
/// was set to shows a turn after it closes: what's picked runs before.
#[crate::test]
fn set_while_its_menu_is_open_it_changes_once_that_closes(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_status_item(Some(item("half.svg", "Play", Play))));
    cx.simulate_status_menu(true);
    cx.update(|cx| cx.set_status_item(None));
    cx.update(|cx| cx.set_status_item(Some(item("half.svg", "Pause", Pause))));
    cx.run_until_parked();
    assert_eq!(shown(cx).unwrap(), "Play", "still open");
    cx.simulate_status_menu(false);
    assert_eq!(shown(cx).unwrap(), "Play", "what's picked is yet to run");
    // Opened again before it changed, it still waits.
    cx.simulate_status_menu(true);
    cx.run_until_parked();
    assert_eq!(shown(cx).unwrap(), "Play");
    cx.simulate_status_menu(false);
    cx.run_until_parked();
    assert_eq!(shown(cx).unwrap(), "Pause");
}

#[crate::test]
fn set_to_none_while_its_menu_is_open_it_goes_once_that_closes(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_status_item(Some(item("half.svg", "Play", Play))));
    cx.simulate_status_menu(true);
    cx.update(|cx| cx.set_status_item(None));
    assert_eq!(shown(cx).unwrap(), "Play");
    cx.simulate_status_menu(false);
    cx.run_until_parked();
    assert_eq!(shown(cx), None);
}

/// The icon is handed to the system as how much of each pixel it covers;
/// one that can't be drawn as none at all, for its name to show.
#[crate::test]
fn its_icon_is_drawn_from_its_asset(cx: &mut TestAppContext) {
    let mask = |icon, cx: &mut TestAppContext| {
        cx.update(|cx| {
            cx.svg_renderer = crate::SvgRenderer::new(std::sync::Arc::new(Half));
            cx.set_status_item(None);
            cx.set_status_item(Some(item(icon, "Play", Play)));
        });
        cx.status_icon()
    };
    let half = mask("half.svg", cx);
    assert_eq!(half.len(), STATUS_ICON_SIZE * STATUS_ICON_SIZE);
    for row in half.chunks(STATUS_ICON_SIZE) {
        let (left, right) = row.split_at(STATUS_ICON_SIZE / 2);
        assert!(left.iter().all(|&covered| covered == 255), "{row:?}");
        assert!(right.iter().all(|&covered| covered == 0), "{row:?}");
    }
    assert!(mask("gone.svg", cx).is_empty());
}

#[crate::test]
fn an_app_is_in_the_dock_unless_its_taken_out(cx: &mut TestAppContext) {
    assert!(cx.in_dock());
    cx.update(|cx| cx.set_in_dock(false));
    assert!(!cx.in_dock());
    cx.update(|cx| cx.set_in_dock(true));
    assert!(cx.in_dock());
}

#[crate::test]
fn a_window_opening_is_heard_once_its_there(cx: &mut TestAppContext) {
    let heard = Rc::new(Cell::new(0));
    let hears = cx.update(|cx| {
        let heard = Rc::clone(&heard);
        cx.on_window_opened(move |cx| heard.set(heard.get() * 10 + cx.windows().len()))
    });
    cx.add_window(|_, _| Empty);
    let second = cx.add_window(|_, _| Empty);
    assert_eq!(heard.get(), 12, "each, once it's among the windows");
    second
        .update(cx, |_, window, _| window.remove_window())
        .unwrap();
    assert_eq!(heard.get(), 12, "not one closing");
    drop(hears);
    cx.add_window(|_, _| Empty);
    assert_eq!(heard.get(), 12, "no longer");
}
