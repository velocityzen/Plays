//! The window's few controls: a text field, a choice among a few, a
//! button and a slider, in the window's colors.

use gpui::{
    App, Bounds, Context, DispatchPhase, Div, ElementId, EventEmitter, FocusHandle, Focusable,
    Hsla, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, Render, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Window, canvas, div, px, relative, rgb,
};

/// The window's colors.
pub mod colors {
    use gpui::{Hsla, rgb};

    pub fn background() -> Hsla {
        rgb(0x1d1f21).into()
    }
    pub fn panel() -> Hsla {
        rgb(0x26292c).into()
    }
    pub fn border() -> Hsla {
        rgb(0x3a3e42).into()
    }
    pub fn text() -> Hsla {
        rgb(0xe8e8e8).into()
    }
    pub fn muted() -> Hsla {
        rgb(0x9aa0a6).into()
    }
    pub fn accent() -> Hsla {
        rgb(0x4c8dff).into()
    }
    pub fn warning() -> Hsla {
        rgb(0xf2b134).into()
    }
}

/// A line of text that's typed in: Enter, or leaving it, gives what's
/// typed.
pub struct TextField {
    text: String,
    placeholder: SharedString,
    /// Shown as dots.
    secret: bool,
    focus: FocusHandle,
}

/// What's typed in a field, given.
pub struct Typed(pub String);

impl EventEmitter<Typed> for TextField {}

impl TextField {
    pub fn new(
        text: impl Into<String>,
        placeholder: impl Into<SharedString>,
        secret: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        cx.on_blur(&focus, window, |this, _, cx| this.give(cx))
            .detach();
        Self {
            text: text.into(),
            placeholder: placeholder.into(),
            secret,
            focus,
        }
    }

    #[cfg(test)]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Show `text`, as given from elsewhere.
    pub fn set_text(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.text = text.into();
        cx.notify();
    }

    fn give(&mut self, cx: &mut Context<Self>) {
        cx.emit(Typed(self.text.clone()));
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        match keystroke.key.as_str() {
            // Leaving it gives what's typed.
            "enter" | "escape" => window.blur(),
            "backspace" => {
                self.text.pop();
            }
            _ if modifiers.platform || modifiers.control || modifiers.function => return,
            _ => match &keystroke.key_char {
                Some(typed) if !typed.chars().any(char::is_control) => self.text.push_str(typed),
                _ => return,
            },
        }
        cx.stop_propagation();
        cx.notify();
    }
}

impl Focusable for TextField {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus.is_focused(window);
        let shown = match self.secret {
            true => "•".repeat(self.text.chars().count()),
            false => self.text.clone(),
        };
        let (shown, color) = match shown.is_empty() && !focused {
            true => (self.placeholder.to_string(), colors::muted()),
            false => (shown, colors::text()),
        };
        let caret = if focused { "▏" } else { "" };
        div()
            .id("field")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .on_click(cx.listener(|this, _, window, _| window.focus(&this.focus)))
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(match focused {
                true => colors::accent(),
                false => colors::border(),
            })
            .bg(colors::background())
            .text_color(color)
            .cursor_text()
            .child(format!("{shown}{caret}"))
    }
}

/// A slider, from 0 at its left to 1 at its right: it's dragged, or
/// pressed where it goes.
pub struct Slider {
    share: f64,
    sliding: bool,
}

/// Where the slider is, as it slides; `done` once it's let go.
pub struct Slid {
    pub share: f64,
    pub done: bool,
}

impl EventEmitter<Slid> for Slider {}

impl Slider {
    pub fn new(share: f64) -> Self {
        Self {
            share: share.clamp(0.0, 1.0),
            sliding: false,
        }
    }

    #[cfg(test)]
    pub fn share(&self) -> f64 {
        self.share
    }

    fn slide(&mut self, share: f64, done: bool, cx: &mut Context<Self>) {
        self.share = share;
        self.sliding = !done;
        cx.emit(Slid { share, done });
        cx.notify();
    }
}

/// The share of `bounds`' width that `at` is across it.
fn share_at(bounds: Bounds<Pixels>, at: Point<Pixels>) -> f64 {
    let width = f64::from(bounds.size.width);
    if width <= 0.0 {
        return 0.0;
    }
    (f64::from(at.x - bounds.origin.x) / width).clamp(0.0, 1.0)
}

impl Render for Slider {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let share = self.share as f32;
        // What's pressed in it slides it, and the mouse drags it while
        // it's down, in it or not.
        let listen = move |bounds: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
            let pressed = this.clone();
            window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble
                    && event.button == MouseButton::Left
                    && bounds.contains(&event.position)
                {
                    let share = share_at(bounds, event.position);
                    let _ = pressed.update(cx, |slider, cx| slider.slide(share, false, cx));
                }
            });
            let dragged = this.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble && event.pressed_button == Some(MouseButton::Left)
                {
                    let share = share_at(bounds, event.position);
                    let _ = dragged.update(cx, |slider, cx| {
                        if slider.sliding {
                            slider.slide(share, false, cx);
                        }
                    });
                }
            });
            let let_go = this.clone();
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
                    let share = share_at(bounds, event.position);
                    let _ = let_go.update(cx, |slider, cx| {
                        if slider.sliding {
                            slider.slide(share, true, cx);
                        }
                    });
                }
            });
        };
        div()
            .id("slider")
            .debug_selector(|| "slider".into())
            .relative()
            .w_full()
            .h(px(18.))
            .cursor_pointer()
            .child(
                div()
                    .absolute()
                    .top(px(7.))
                    .h(px(4.))
                    .w_full()
                    .rounded_full()
                    .bg(colors::border()),
            )
            .child(
                div()
                    .absolute()
                    .top(px(7.))
                    .h(px(4.))
                    .w(relative(share))
                    .rounded_full()
                    .bg(colors::accent()),
            )
            .child(
                div()
                    .absolute()
                    .top(px(2.))
                    .left(relative(share))
                    .ml(px(-7.))
                    .size(px(14.))
                    .rounded_full()
                    .bg(colors::text()),
            )
            .child(canvas(|_, _, _| (), listen).absolute().size_full())
    }
}

/// A row of choices, the one chosen marked.
pub fn choices<T: Copy + PartialEq + 'static>(
    id: &'static str,
    all: &[T],
    chosen: T,
    name: impl Fn(T) -> &'static str,
    on_choose: impl Fn(T, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    div()
        .flex()
        .flex_wrap()
        .gap_1()
        .children(all.iter().enumerate().map(|(at, &choice)| {
            let on_choose = on_choose.clone();
            let picked = choice == chosen;
            pill(
                ElementId::NamedInteger(id.into(), at as u64),
                name(choice),
                picked,
            )
            .on_click(move |_, window, cx| on_choose(choice, window, cx))
        }))
}

/// A button, saying `label`.
pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    pill(id.into(), label, false)
}

fn pill(id: ElementId, label: impl Into<SharedString>, picked: bool) -> Stateful<Div> {
    let (background, color): (Hsla, Hsla) = match picked {
        true => (colors::accent(), rgb(0xffffff).into()),
        false => (colors::panel(), colors::text()),
    };
    div()
        .id(id)
        .px_2()
        .py(px(3.))
        .rounded_md()
        .border_1()
        .border_color(colors::border())
        .bg(background)
        .text_color(color)
        .cursor_pointer()
        .hover(move |style| match picked {
            true => style,
            false => style.bg(colors::border()),
        })
        .child(label.into())
}

#[cfg(test)]
#[path = "tests/widgets.rs"]
mod tests;
