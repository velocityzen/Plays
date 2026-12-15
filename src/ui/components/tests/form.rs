//! A form's groups and rows in each size.

use gpui::prelude::*;
use gpui::{Bounds, Context, Pixels, TestAppContext, VisualTestContext, Window, div};

use super::{FormGroup, FormRow};
use crate::testing::{open_tabbed, painted};
use crate::ui::components::{ComponentSize, Sizable};

/// A group of one row in each size: small, medium as asked, and medium as
/// none is asked.
struct Forms;

fn form(name: &'static str, size: Option<ComponentSize>) -> impl IntoElement {
    let row = FormRow::new(
        format!("{name} label"),
        div().child(format!("{name} value")),
    );
    let group = FormGroup::new().title(format!("{name} heading"));
    let (row, group) = match size {
        Some(size) => (row.with_size(size), group.with_size(size)),
        None => (row, group),
    };
    div()
        .debug_selector(move || name.into())
        .child(group.child(row))
}

impl Render for Forms {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap_4()
            .p_4()
            .child(form("small", Some(ComponentSize::Small)))
            .child(form("medium", Some(ComponentSize::Medium)))
            .child(form("unsized", None))
    }
}

fn open(cx: &mut TestAppContext) -> &mut VisualTestContext {
    open_tabbed(cx, |_, _| Forms).1
}

/// Where the text `text` is painted.
fn text(cx: &mut VisualTestContext, text: &str) -> Bounds<Pixels> {
    painted(cx)
        .into_iter()
        .find(|(painted, _)| painted == text)
        .unwrap_or_else(|| panic!("{text} isn't painted"))
        .1
}

fn form_bounds(cx: &mut VisualTestContext, name: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(name)
        .unwrap_or_else(|| panic!("{name} isn't drawn"))
}

#[gpui::test]
fn a_small_form_has_smaller_text_and_takes_less_room(cx: &mut TestAppContext) {
    let cx = open(cx);
    for part in ["heading", "label"] {
        let small = text(cx, &format!("small {part}"));
        let medium = text(cx, &format!("medium {part}"));
        assert!(
            small.size.height < medium.size.height,
            "{part}: {small:?} against {medium:?}"
        );
    }
    let small = form_bounds(cx, "small");
    let medium = form_bounds(cx, "medium");
    assert!(
        small.size.height < medium.size.height,
        "{small:?} against {medium:?}"
    );
}

#[gpui::test]
fn a_form_given_no_size_is_a_medium_one(cx: &mut TestAppContext) {
    let cx = open(cx);
    for part in ["heading", "label", "value"] {
        let unsized_ = text(cx, &format!("unsized {part}"));
        let medium = text(cx, &format!("medium {part}"));
        assert_eq!(unsized_.size.height, medium.size.height, "{part}");
    }
    let unsized_ = form_bounds(cx, "unsized");
    let medium = form_bounds(cx, "medium");
    assert_eq!(unsized_.size.height, medium.size.height);
}
