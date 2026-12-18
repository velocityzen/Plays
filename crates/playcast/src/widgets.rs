//! The window's few controls: a text field, a choice among a few, and a
//! button, in the window's colors.

use gpui::{
    App, Context, Div, ElementId, EventEmitter, FocusHandle, Focusable, Hsla, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, Render, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Window, div, px, rgb,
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
