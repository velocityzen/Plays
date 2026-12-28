//! The name sheet in a window of its own.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::TestAppContext;

use super::*;
use crate::testing::{click, press, set_up, shows};

/// A name that won't do keeps it up, to say another; once it's closed, a
/// second click that comes before it's drawn again says nothing.
#[gpui::test]
fn it_says_names_and_that_its_dismissed_till_its_closed(cx: &mut TestAppContext) {
    cx.update(set_up);
    let (sheet, cx) = cx.add_window_view(|window, cx| {
        NameSheet::new("rename", "Rename", Some("Den"), None, window, cx)
    });
    let names = Rc::new(RefCell::new(Vec::new()));
    let dismissed = Rc::new(RefCell::new(0));
    let (said, times) = (Rc::clone(&names), Rc::clone(&dismissed));
    cx.update(|window, cx| {
        window.activate_window();
        cx.subscribe(&sheet, move |_, event, _| match event {
            NameEvent::Name(name) => said.borrow_mut().push(name.clone()),
            NameEvent::Dismiss => *times.borrow_mut() += 1,
        })
        .detach();
    });
    cx.run_until_parked();

    press(cx, "enter");
    sheet.update(cx, |sheet, cx| {
        sheet.show_error("Another is called Den.", cx)
    });
    assert!(shows(cx, "rename-error"));
    cx.simulate_input("Hall");
    click(cx, "name-confirm");
    click(cx, "name-cancel");
    assert_eq!(*names.borrow(), ["Den", "Hall"]);
    assert_eq!(*dismissed.borrow(), 1);

    sheet.update(cx, |sheet, cx| {
        sheet.close(cx);
        sheet.submit(cx);
        sheet.dismiss(cx);
    });
    cx.run_until_parked();
    assert_eq!(names.borrow().len(), 2);
    assert_eq!(*dismissed.borrow(), 1);
}

/// Asking what to call something new, its button saves.
#[gpui::test]
fn it_saves_something_new_or_renames(cx: &mut TestAppContext) {
    cx.update(set_up);
    for (saves, action, placeholder) in [(true, "Save", "Name"), (false, "Rename", "No name")] {
        let (sheet, cx) = cx.add_window_view(|window, cx| {
            let sheet = NameSheet::new("name", "Preset", None, None, window, cx);
            if saves { sheet.saves(cx) } else { sheet }
        });
        let painted: Vec<String> = (crate::testing::painted(cx).into_iter())
            .map(|(text, _)| text.to_string())
            .collect();
        assert_eq!(painted, ["Preset", "Cancel", action]);
        let empty = sheet.read_with(cx, |sheet, cx| {
            sheet.input.read(cx).placeholder().to_owned()
        });
        assert_eq!(empty, placeholder);
    }
}
