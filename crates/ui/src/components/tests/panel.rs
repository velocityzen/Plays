//! What a scrollable panel too short for what's in it scrolls, how each
//! look draws under it, where a see-through window has what's behind it
//! blurred, the line round it, the color of a note's text, and how a
//! sheet's card is laid out.

use gpui::prelude::*;
use gpui::{
    Background, Behind, Context, Corners, Pixels, ScrollDelta, ScrollWheelEvent, TestAppContext,
    VisualTestContext, Window, WindowBackgroundAppearance, div, point, px,
};

use super::{ComponentSize, Panel};
use crate::testing::{click, find, set_up};
use crate::theme::{Look, PanelLook, Theme, ThemeMode, backdrop, panel, radius, sheet};

const ROWS: usize = 10;
const ROW: Pixels = px(30.);
/// The room inside each panel's top and bottom.
const PADDING: Pixels = px(8.);

/// Two panels side by side, drawn from one place, each `ROWS` rows and at
/// most `tall`, both scrollable or neither.
struct Panels {
    tall: Pixels,
    scrollable: bool,
}

impl Render for Panels {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .items_start()
            .gap_4()
            .p_4()
            .children(["left", "right"].map(|side| column(side, self.tall, self.scrollable)))
    }
}

/// `side`'s panel, its rows tagged `side-0` and on, reading "side 0" and
/// on.
fn column(side: &'static str, tall: Pixels, scrollable: bool) -> Panel {
    Panel::new()
        .id(side)
        .w(px(120.))
        .max_h(tall)
        .py(PADDING)
        .when(scrollable, Panel::scrollable)
        .children((0..ROWS).map(|at| {
            div()
                .debug_selector(move || format!("{side}-{at}"))
                .h(ROW)
                .child(format!("{side} {at}"))
        }))
}

/// A window of two scrollable panels at most `tall`.
fn open(cx: &mut TestAppContext, tall: Pixels) -> &mut VisualTestContext {
    open_with(cx, tall, true)
}

fn open_with(cx: &mut TestAppContext, tall: Pixels, scrollable: bool) -> &mut VisualTestContext {
    cx.update(set_up);
    let (_, cx) = cx.add_window_view(move |_, _| Panels { tall, scrollable });
    cx.run_until_parked();
    cx
}

/// Turn the wheel over the middle of the element tagged `over`, `times`
/// times, as if to see further down.
fn wheel(cx: &mut VisualTestContext, over: &'static str, times: usize) {
    for _ in 0..times {
        let position = find(cx, over).center();
        cx.simulate_event(ScrollWheelEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), px(-40.))),
            ..ScrollWheelEvent::default()
        });
        cx.run_until_parked();
    }
}

#[gpui::test]
fn a_scrollable_panel_too_short_for_whats_in_it_scrolls_to_the_rest(cx: &mut TestAppContext) {
    let cx = open(cx, px(100.));
    let panel = find(cx, "left");
    assert_eq!(panel.size.height, px(100.), "no taller than it may be");
    assert!(
        find(cx, "left-9").top() > panel.bottom(),
        "its last row out of sight"
    );
    wheel(cx, "left", 20);
    assert_eq!(find(cx, "left"), panel, "the panel itself stays put");
    let (first, last) = (find(cx, "left-0"), find(cx, "left-9"));
    assert!(
        panel.top() + PADDING <= last.top() && last.bottom() <= panel.bottom() - PADDING,
        "its last row in sight, inside its padding: {last:?} in {panel:?}"
    );
    assert!(first.bottom() < panel.top(), "its first gone up: {first:?}");
}

#[gpui::test]
fn a_scrollable_panel_shows_what_scrolls_only_inside_its_padding(cx: &mut TestAppContext) {
    let cx = open(cx, px(100.));
    wheel(cx, "left", 1);
    let panel = find(cx, "left");
    let clips: Vec<_> = cx
        .update(|window, _| window.painted_text_clips())
        .into_iter()
        .filter(|(text, _)| text.starts_with("left"))
        .collect();
    assert!(!clips.is_empty(), "its rows are drawn");
    for (text, clip) in clips {
        assert!(
            panel.top() + PADDING <= clip.top() && clip.bottom() <= panel.bottom() - PADDING,
            "{text:?} clipped to {clip:?}, inside {panel:?}'s padding"
        );
    }
}

#[gpui::test]
fn panels_drawn_from_one_place_scroll_on_their_own(cx: &mut TestAppContext) {
    let cx = open(cx, px(100.));
    let right = find(cx, "right-0");
    wheel(cx, "left", 3);
    assert!(
        find(cx, "left-0").top() < right.top(),
        "the left one scrolls"
    );
    assert_eq!(find(cx, "right-0"), right, "the right one doesn't");
}

#[gpui::test]
fn a_panel_not_made_scrollable_keeps_what_doesnt_fit_out_of_sight(cx: &mut TestAppContext) {
    let cx = open_with(cx, px(100.), false);
    let (panel, first) = (find(cx, "left"), find(cx, "left-0"));
    assert_eq!(panel.size.height, px(100.), "no taller than it may be");
    wheel(cx, "left", 20);
    assert_eq!(find(cx, "left-0"), first, "nothing in it moves");
    assert!(
        find(cx, "left-9").top() > panel.bottom(),
        "its last row still out of sight"
    );
}

#[gpui::test]
fn a_scrollable_panel_with_room_for_whats_in_it_stays_put(cx: &mut TestAppContext) {
    let cx = open(cx, px(400.));
    let (panel, first) = (find(cx, "left"), find(cx, "left-0"));
    assert!(panel.size.height < px(400.), "as tall as its rows");
    wheel(cx, "left", 3);
    assert_eq!(find(cx, "left-0"), first);
}

/// How each look draws what's under a panel, drawn off
/// screen by the renderer windows use on macOS (Linux's has the same
/// shaders in WGSL).
#[cfg(target_os = "macos")]
#[path = "panel+macos.rs"]
mod looks;

/// A panel over the picture, in a window see-through or not.
struct OverThePicture {
    see_through: bool,
}

impl Render for OverThePicture {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        window.set_background_appearance(if self.see_through {
            WindowBackgroundAppearance::Transparent
        } else {
            WindowBackgroundAppearance::Opaque
        });
        div().size_full().p_8().child(
            Panel::new()
                .id("over")
                .w(px(200.))
                .h(px(80.))
                .child("over the picture"),
        )
    }
}

#[gpui::test]
fn a_panel_has_whats_behind_a_see_through_window_blurred_or_under_glass_as_its_look_asks(
    cx: &mut TestAppContext,
) {
    cx.update(set_up);
    let (view, cx) = cx.add_window_view(|_, _| OverThePicture { see_through: true });
    cx.run_until_parked();
    let panel = find(cx, "over");
    let regions = cx.behind_regions();
    assert_eq!(regions.len(), 1, "{regions:?}");
    let region = &regions[0];
    assert_eq!(region.bounds, panel);
    let corner = ComponentSize::default().pick(radius::PANEL);
    assert_eq!(region.corner_radii, Corners::all(corner));
    assert!(region.corner_smoothing > 0., "a superellipse's corners");
    assert_eq!(region.opacity, 1.);
    assert_eq!(region.behind, Behind::Blurred, "Frosted, as panels start");
    let asking = |cx: &mut VisualTestContext| {
        cx.update(|window, _| window.painted_backdrops())
            .iter()
            .map(|(_, style)| style.behind)
            .collect::<Vec<_>>()
    };
    assert_eq!(asking(cx), [Behind::Blurred]);

    // Nowhere in an opaque window.
    view.update(cx, |over, cx| {
        over.see_through = false;
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(cx.behind_regions(), []);
    view.update(cx, |over, cx| {
        over.see_through = true;
        cx.notify();
    });
    // Under glass as Glass and Glow, blurred as Tint, and nothing as Plain,
    // which has no backdrop.
    let look = |panels, cx: &mut VisualTestContext| {
        look(cx, ThemeMode::System, panels);
        cx.behind_regions()
    };
    for (panels, behind) in [
        (PanelLook::Glass, Behind::Glass),
        (PanelLook::Glow, Behind::Glass),
        (PanelLook::Tint, Behind::Blurred),
    ] {
        let regions = look(panels, cx);
        assert_eq!(regions.len(), 1, "{panels:?}: {regions:?}");
        assert_eq!(
            (regions[0].bounds, regions[0].behind),
            (panel, behind),
            "{panels:?}"
        );
        assert_eq!(asking(cx), [behind], "{panels:?}");
    }
    assert_eq!(look(PanelLook::Plain, cx), []);
    assert_eq!(look(PanelLook::Frosted, cx), regions);
}

/// Two notes, in a window whose text is of another color: one sized from
/// outside, as Buffering is, one not.
struct Notes;

impl Render for Notes {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .gap_4()
            .p_4()
            .text_color(gpui::red())
            .child(Panel::note("Small").text_xs())
            .child(Panel::note("Usual"))
    }
}

#[gpui::test]
fn a_notes_text_is_the_themes_however_its_sized(cx: &mut TestAppContext) {
    cx.update(set_up);
    let (_, cx) = cx.add_window_view(|_, _| Notes);
    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        look(cx, mode, PanelLook::Frosted);
        let (colors, theme) =
            cx.update(|window, cx| (window.painted_text_colors(), Theme::get(window, cx)));
        assert_eq!(colors.len(), 2, "{colors:?}");
        for (text, color) in colors {
            assert_eq!(color, theme.text, "{mode:?}: {text}");
        }
    }
    let lines = cx.update(|window, _| window.painted_text());
    let height = |text: &str| {
        let (_, at) = (lines.iter())
            .find(|(line, _)| line.as_ref() == text)
            .unwrap_or_else(|| panic!("{text} in {lines:?}"));
        at.size.height
    };
    assert!(height("Small") < height("Usual"), "sized as it's told");
}

/// A sheet's card, `own` styles set on it, with two rows on it, where
/// there's `room` across for it.
struct OnACard {
    room: Pixels,
    own: fn(Panel) -> Panel,
}

impl Render for OnACard {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let rows = ["first", "second"].map(|row| div().debug_selector(|| row.into()).h(ROW));
        let card = Panel::sheet().id("card").children(rows);
        div().w(self.room).child((self.own)(card))
    }
}

/// The room between a sheet's card's edge and what's on it: its border and
/// its padding.
const CARD_ROOM: Pixels = px(17.);

fn open_card(
    cx: &mut TestAppContext,
    room: Pixels,
    own: fn(Panel) -> Panel,
) -> &mut VisualTestContext {
    cx.update(set_up);
    let (_, cx) = cx.add_window_view(move |_, _| OnACard { room, own });
    cx.run_until_parked();
    cx
}

#[gpui::test]
fn a_sheets_card_is_as_wide_as_sheets_are_whats_on_it_apart(cx: &mut TestAppContext) {
    let cx = open_card(cx, sheet::WIDTH * 2., |card| card);
    let (card, first, second) = (find(cx, "card"), find(cx, "first"), find(cx, "second"));
    assert_eq!(card.size.width, sheet::WIDTH);
    assert_eq!(first.origin, card.origin + point(CARD_ROOM, CARD_ROOM));
    assert_eq!(first.right(), card.right() - CARD_ROOM);
    assert!(second.top() > first.bottom(), "{second:?} under {first:?}");
    assert_eq!(second.left(), first.left());
    assert_eq!(second.bottom(), card.bottom() - CARD_ROOM);
}

#[gpui::test]
fn a_sheets_card_narrows_to_the_room_there_is(cx: &mut TestAppContext) {
    let room = sheet::WIDTH / 2.;
    let cx = open_card(cx, room, |card| card);
    let (card, first) = (find(cx, "card"), find(cx, "first"));
    assert_eq!(card.size.width, room);
    assert_eq!(first.right(), card.right() - CARD_ROOM, "still padded");
}

/// As the palette's is.
#[gpui::test]
fn styles_set_on_a_sheets_card_win_over_its_own(cx: &mut TestAppContext) {
    let wide = sheet::WIDTH + px(80.);
    let cx = open_card(cx, sheet::WIDTH * 2., |card| {
        card.w(sheet::WIDTH + px(80.)).gap_0().p_0()
    });
    let (card, first, second) = (find(cx, "card"), find(cx, "first"), find(cx, "second"));
    let border = px(1.);
    assert_eq!(card.size.width, wide);
    assert_eq!(first.origin, card.origin + point(border, border));
    assert_eq!(second.top(), first.bottom());
}

/// Look so from now on, drawn again.
fn look(cx: &mut VisualTestContext, mode: ThemeMode, panels: PanelLook) {
    cx.update(|_, cx| Look { mode, panels }.set(cx));
    cx.run_until_parked();
}

/// One of each kind of panel, apart from each other, over something that
/// counts the clicks reaching it.
#[derive(Default)]
struct EachKind {
    under: usize,
}

const KINDS: [&str; 4] = ["panel", "note", "menu", "sheet"];

impl Render for EachKind {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let kinds = [
            Panel::new().child("A panel"),
            Panel::note("A note"),
            Panel::menu().child("A menu"),
            Panel::sheet().child("On a sheet"),
        ];
        div()
            .id("under")
            .size_full()
            .flex()
            .flex_col()
            .items_start()
            .gap_4()
            .on_click(cx.listener(|this, _, _, _| this.under += 1))
            .children(KINDS.into_iter().zip(kinds).map(|(id, panel)| panel.id(id)))
    }
}

#[gpui::test]
fn every_kind_of_panel_has_the_one_look_in_dark_mode_and_light(cx: &mut TestAppContext) {
    cx.update(set_up);
    let (_, cx) = cx.add_window_view(|_, _| EachKind::default());
    for (mode, dark) in [(ThemeMode::Dark, true), (ThemeMode::Light, false)] {
        for panels in [
            PanelLook::Frosted,
            PanelLook::Glass,
            PanelLook::Glow,
            PanelLook::Tint,
        ] {
            look(cx, mode, panels);
            let style = backdrop::for_look(panels, dark).unwrap();
            let drawn = KINDS.map(|kind| (find(cx, kind), style));
            let backdrops = cx.update(|window, _| window.painted_backdrops());
            assert_eq!(backdrops, drawn, "{mode:?}, {panels:?}");
        }

        look(cx, mode, PanelLook::Plain);
        assert_eq!(cx.update(|window, _| window.painted_backdrops()), []);
        let plain = Background::from(backdrop::plain(dark));
        for kind in KINDS {
            let at = find(cx, kind);
            let quads = cx.update(|window, _| window.painted_quads());
            assert!(quads.contains(&(at, plain)), "{mode:?}: {kind} is plain");
        }
    }
}

/// The line round a panel is its own, fainter than the system's separators
/// (a tenth of black or white on macOS), white on black and black on white.
#[gpui::test]
fn every_kind_of_panel_has_the_one_faint_line_round_it_whatever_its_look(cx: &mut TestAppContext) {
    cx.update(set_up);
    let (_, cx) = cx.add_window_view(|_, _| EachKind::default());
    for (mode, dark) in [(ThemeMode::Dark, true), (ThemeMode::Light, false)] {
        let line = panel::line(dark);
        assert!(line.a > 0. && line.a < 0.1, "{mode:?}");
        assert_eq!(line.l, if dark { 1. } else { 0. }, "{mode:?}");
        for panels in [PanelLook::Glow, PanelLook::Tint, PanelLook::Plain] {
            look(cx, mode, panels);
            let borders = cx.update(|window, _| window.painted_borders());
            for kind in KINDS {
                let at = find(cx, kind);
                let mut drawn: Vec<_> = (borders.iter())
                    .filter(|(bounds, ..)| *bounds == at)
                    .map(|(_, widths, color, _)| (*widths, *color))
                    .collect();
                // Drawn a side at a time.
                drawn.dedup();
                let expected = (gpui::Edges::all(panel::BORDER), line);
                assert_eq!(drawn, [expected], "{mode:?}, {panels:?}: {kind}");
            }
        }
    }
}

/// A menu's clicks are its own; a note's or another panel's are what's
/// under it's too, unless it takes the mouse.
#[gpui::test]
fn a_menu_takes_the_mouse_and_other_panels_leave_it(cx: &mut TestAppContext) {
    cx.update(set_up);
    let (view, cx) = cx.add_window_view(|_, _| EachKind::default());
    cx.run_until_parked();
    for (kind, reaching) in [("panel", 1), ("note", 2), ("menu", 2)] {
        click(cx, kind);
        assert_eq!(view.read_with(cx, |view, _| view.under), reaching, "{kind}");
    }
}
