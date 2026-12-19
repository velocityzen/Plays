//! A form's groups and rows in each size.

use gpui::prelude::*;
use gpui::{Bounds, Context, Pixels, TestAppContext, VisualTestContext, Window, div};

use super::{FormGroup, FormRow};
use crate::components::{ComponentSize, Sizable};
use crate::testing::{click, open_tabbed, painted, press, shows, tab_to};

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

/// A group its heading folds: whether it's open, and what it was told.
struct Folding {
    open: bool,
    told: Vec<bool>,
}

impl Render for Folding {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let group = FormGroup::new()
            .title("Heading")
            .foldable("fold", self.open, move |&open, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.open = open;
                    this.told.push(open);
                    cx.notify();
                });
            })
            .child(FormRow::new(
                "Label",
                div().debug_selector(|| "row".into()).child("Value"),
            ));
        div().p_4().child(group)
    }
}

fn folding(open: bool, cx: &mut TestAppContext) -> (gpui::Entity<Folding>, &mut VisualTestContext) {
    open_tabbed(cx, move |_, _| Folding {
        open,
        told: Vec::new(),
    })
}

fn told(view: &gpui::Entity<Folding>, cx: &mut VisualTestContext) -> Vec<bool> {
    view.read_with(cx, |view, _| view.told.clone())
}

#[gpui::test]
fn a_folded_group_shows_only_its_heading(cx: &mut TestAppContext) {
    let (view, cx) = folding(true, cx);
    assert!(shows(cx, "fold"));
    assert!(shows(cx, "fold-rows"));
    assert!(shows(cx, "row"));
    let open_heading = text(cx, "Heading");

    view.update(cx, |view, cx| {
        view.open = false;
        cx.notify();
    });
    assert!(shows(cx, "fold"));
    assert!(!shows(cx, "fold-rows"));
    assert!(!shows(cx, "row"));
    assert!(painted(cx).iter().all(|(painted, _)| painted != "Label"));
    // Its heading is where it was open.
    assert_eq!(text(cx, "Heading"), open_heading);
}

#[gpui::test]
fn a_click_on_its_heading_folds_it_and_opens_it(cx: &mut TestAppContext) {
    let (view, cx) = folding(true, cx);
    click(cx, "fold");
    assert_eq!(told(&view, cx), [false]);
    assert!(!shows(cx, "row"));
    click(cx, "fold");
    assert_eq!(told(&view, cx), [false, true]);
    assert!(shows(cx, "row"));
}

#[gpui::test]
fn a_click_on_its_rows_folds_nothing(cx: &mut TestAppContext) {
    let (view, cx) = folding(true, cx);
    click(cx, "row");
    assert!(told(&view, cx).is_empty());
    assert!(shows(cx, "row"));
}

#[gpui::test]
fn space_or_return_on_its_heading_folds_it_and_opens_it(cx: &mut TestAppContext) {
    let (view, cx) = folding(true, cx);
    tab_to(cx, "fold");
    press(cx, "space");
    assert_eq!(told(&view, cx), [false]);
    assert!(!shows(cx, "row"));
    press(cx, "enter");
    assert_eq!(told(&view, cx), [false, true]);
    assert!(shows(cx, "row"));
}
