use gpui::prelude::*;
use gpui::{
    App, ClickEvent, ElementId, Hsla, Refineable, SharedString, StyleRefinement, Window, div,
    transparent_black, white,
};

use super::{ClickHandler, ComponentSize, ControlFrame, Icon, Sizable, Tooltip};
use crate::focus::{self, KeyFocus};
use crate::theme::controls::{
    BUTTON_ICON, DISABLED, FILLED_ACTIVE, FILLED_HOVER, HEIGHT, SECONDARY, TINT, TINT_ACTIVE,
    TINT_HOVER, WIDE_PADDING,
};
use crate::theme::{Theme, overlay, radius};

/// The appearance of a button.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum ButtonVariant {
    /// The surface color with a thin border.
    #[default]
    Normal,
    /// Like `Normal`, but translucent. Use it in a translucent window.
    Clear,
    /// Filled with the accent color, for the main action of a sheet.
    Primary,
    /// Tinted with the accent color, for an action that is less important than
    /// the main action, but more important than the others.
    Secondary,
    /// Filled with the danger color, for an action that destroys something.
    Danger,
    /// Only the label and the icon, without a background until the mouse is
    /// over the button.
    Ghost,
    /// Text in the accent color, which is underlined while the mouse is over
    /// it.
    Link,
    /// A square with only an icon, without a background until the mouse is
    /// over the button.
    Icon,
}

/// The side of the label where the icon of a button is.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum IconSide {
    #[default]
    Left,
    /// At the far end, such as the chevron of a button that opens a menu.
    Right,
}

/// A button with a label, or with only an icon.
///
/// A button with a label can also show an icon on one side and a keyboard
/// shortcut after the label. For a square button with only an icon, use
/// [`Button::icon`].
///
/// Size and place the button like a `div`. Styles that you set replace the
/// styles of the button. If the label is too long for the width, it is
/// truncated.
///
/// While the user drags the window, the button does not react to the mouse and
/// does not show its tooltip.
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: Option<SharedString>,
    icon: Option<SharedString>,
    icon_side: IconSide,
    icon_color: Option<Hsla>,
    shortcut: Option<SharedString>,
    variant: ButtonVariant,
    size: ComponentSize,
    wide: bool,
    overlay: bool,
    selected: bool,
    disabled: bool,
    tooltip: Option<Tooltip>,
    on_click: Option<ClickHandler>,
    style: StyleRefinement,
}

impl Button {
    /// Creates a button with a label, in the [`Normal`](ButtonVariant::Normal)
    /// variant and the medium size.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::build(id.into(), Some(label.into()), None, ButtonVariant::Normal)
    }

    /// Creates a square button with only an icon.
    ///
    /// `icon` is the name of the icon, as in [`Icon::new`].
    pub fn icon(id: impl Into<ElementId>, icon: impl Into<SharedString>) -> Self {
        Self::build(id.into(), None, Some(icon.into()), ButtonVariant::Icon)
    }

    fn build(
        id: ElementId,
        label: Option<SharedString>,
        icon: Option<SharedString>,
        variant: ButtonVariant,
    ) -> Self {
        Self {
            id,
            label,
            icon,
            icon_side: IconSide::Left,
            icon_color: None,
            shortcut: None,
            variant,
            size: ComponentSize::Medium,
            wide: false,
            overlay: false,
            selected: false,
            disabled: false,
            tooltip: None,
            on_click: None,
            style: StyleRefinement::default(),
        }
    }

    /// Sets the appearance of the button.
    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    /// Sets the [`Primary`](ButtonVariant::Primary) variant.
    pub fn primary(self) -> Self {
        self.variant(ButtonVariant::Primary)
    }

    /// Sets the [`Ghost`](ButtonVariant::Ghost) variant.
    pub fn ghost(self) -> Self {
        self.variant(ButtonVariant::Ghost)
    }

    /// Sets the [`Link`](ButtonVariant::Link) variant.
    pub fn link(self) -> Self {
        self.variant(ButtonVariant::Link)
    }

    /// Adds an icon before the label.
    ///
    /// A button has one icon, so this replaces an icon that you set before.
    pub fn icon_left(mut self, name: impl Into<SharedString>) -> Self {
        self.icon = Some(name.into());
        self.icon_side = IconSide::Left;
        self
    }

    /// Adds an icon after the label, at the far end of the button.
    ///
    /// A button has one icon, so this replaces an icon that you set before.
    pub fn icon_right(mut self, name: impl Into<SharedString>) -> Self {
        self.icon = Some(name.into());
        self.icon_side = IconSide::Right;
        self
    }

    /// Sets the color of the icon. The default depends on the variant.
    ///
    /// A selected icon button always uses the accent color.
    pub fn icon_color(mut self, color: Hsla) -> Self {
        self.icon_color = Some(color);
        self
    }

    /// Shows a keyboard shortcut after the label, in a dimmer color.
    ///
    /// `keys` is the text to show, such as "⌘O". This does not bind the keys.
    pub fn shortcut(mut self, keys: impl Into<SharedString>) -> Self {
        self.shortcut = Some(keys.into());
        self
    }

    /// Adds more space on the left and right, for a button that stands alone.
    pub fn wide(mut self) -> Self {
        self.wide = true;
        self
    }

    /// Uses colors for a button that is directly on a video, without a panel.
    ///
    /// The colors are the same in light and dark mode. They affect only the
    /// ghost and icon variants.
    pub fn overlay(mut self) -> Self {
        self.overlay = true;
        self
    }

    /// Sets whether the button is selected. Use it for something that is on,
    /// or for the current choice.
    ///
    /// A selected button looks pressed. A selected icon button shows its icon
    /// in the accent color instead. A link button does not change.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Sets whether the button is disabled. A disabled button is dimmed and
    /// ignores clicks.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Adds a tooltip, which says what the button does.
    ///
    /// The tooltip also shows on a disabled button.
    pub fn tooltip(mut self, tooltip: impl Into<Tooltip>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    /// Sets the function to call when the button is clicked.
    ///
    /// In a window with keyboard navigation (see [`focus`]),
    /// Space and Return also click the focused button.
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl Sizable for Button {
    fn with_size(mut self, size: ComponentSize) -> Self {
        self.size = size;
        self
    }
}

impl Styled for Button {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

/// A button's colors: at rest, hovered, pressed and selected.
struct Look {
    background: Hsla,
    border: Hsla,
    text: Hsla,
    icon: Hsla,
    shortcut: Hsla,
    hover: Hsla,
    active: Hsla,
    selected: Hsla,
}

impl Look {
    fn new(variant: ButtonVariant, theme: &Theme, over_video: bool) -> Self {
        let clear = transparent_black();
        let (text, muted, hover, active) = if over_video {
            (
                overlay::text(),
                overlay::text_muted(),
                overlay::hover(),
                overlay::hover(),
            )
        } else {
            (theme.text, theme.text_muted, theme.hover, theme.active)
        };
        let filled = |color: Hsla| Self {
            background: color,
            border: color,
            text: white(),
            icon: white(),
            shortcut: white().opacity(SECONDARY),
            hover: color.opacity(FILLED_HOVER),
            active: color.opacity(FILLED_ACTIVE),
            selected: color.opacity(FILLED_ACTIVE),
        };
        let bare = |text: Hsla, icon: Hsla| Self {
            background: clear,
            border: clear,
            text,
            icon,
            shortcut: muted,
            hover,
            active,
            selected: active,
        };
        match variant {
            ButtonVariant::Normal => Self {
                background: theme.surface,
                border: theme.border,
                text: theme.text,
                icon: theme.text_muted,
                shortcut: theme.text_muted,
                hover: theme.surface_hover,
                active: theme.surface_active,
                selected: theme.surface_active,
            },
            ButtonVariant::Clear => Self {
                background: theme.field,
                border: theme.border,
                selected: theme.active,
                ..bare(theme.text, theme.text_muted)
            },
            ButtonVariant::Primary => filled(theme.accent),
            ButtonVariant::Danger => filled(theme.danger),
            ButtonVariant::Secondary => {
                let accent = theme.accent;
                Self {
                    background: accent.opacity(TINT),
                    border: clear,
                    text: accent,
                    icon: accent,
                    shortcut: accent.opacity(SECONDARY),
                    hover: accent.opacity(TINT_HOVER),
                    active: accent.opacity(TINT_ACTIVE),
                    selected: accent.opacity(TINT_ACTIVE),
                }
            }
            ButtonVariant::Ghost => bare(text, muted),
            // Selected shows in the icon's color, not behind it.
            ButtonVariant::Icon => Self {
                selected: clear,
                ..bare(text, text)
            },
            ButtonVariant::Link => Self {
                hover: clear,
                active: clear,
                selected: clear,
                ..bare(theme.accent, theme.accent)
            },
        }
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            label,
            icon,
            icon_side,
            icon_color,
            shortcut,
            variant,
            size,
            wide,
            overlay,
            selected,
            disabled,
            tooltip,
            on_click,
            style,
        } = self;
        let theme = Theme::get(window, cx);
        let look = Look::new(variant, &theme, overlay);
        let icon_only = variant == ButtonVariant::Icon;
        let icon_color = if icon_only && selected {
            theme.accent
        } else {
            icon_color.unwrap_or(look.icon)
        };
        let icon = icon.map(|name| {
            let icon = Icon::new(name).color(icon_color);
            if icon_only {
                icon.with_size(size)
            } else {
                icon.size(size.pick(BUTTON_ICON))
            }
        });
        let label = label.map(|label| div().min_w_0().truncate().child(label));
        let shortcut = shortcut.map(|keys| div().ml_0p5().text_color(look.shortcut).child(keys));
        let (before, after) = match icon_side {
            IconSide::Left => (icon, None),
            IconSide::Right => (None, icon),
        };
        let (hover, active) = (look.hover, look.active);
        // While its window moves, the mouse only seems to be over it, and a
        // press on it is the window's.
        let moving = window.is_moving();
        // Space or Return presses it, as a click does.
        let stop = (!disabled && on_click.is_some())
            .then(|| focus::tab_stop_handle(id.clone(), window, cx))
            .flatten();
        // Tests find a button by its id, and tell it's selected by an empty
        // mark in it tagged "{id}-selected".
        let selector = id.clone();
        let mark = (cfg!(any(test, feature = "testing")) && selected).then(|| {
            let selector = format!("{selector}-selected");
            div().absolute().debug_selector(move || selector)
        });

        let mut button = div()
            .id(id)
            .debug_selector(move || selector.to_string())
            .control_frame(size)
            .flex_none()
            .gap_1p5()
            .border_color(look.border)
            .bg(if selected {
                look.selected
            } else {
                look.background
            })
            .text_color(look.text)
            .map(|this| match variant {
                ButtonVariant::Icon => this.justify_center().w(size.pick(HEIGHT)).px_0(),
                ButtonVariant::Link => this.px_0(),
                _ if wide => this.px(size.pick(WIDE_PADDING)),
                _ => this,
            })
            .when(icon_side == IconSide::Right, |this| this.justify_between())
            .children(before)
            .children(label)
            .children(shortcut)
            .children(after)
            .children(mark)
            .when_some(tooltip.filter(|_| !moving), |this, tooltip| {
                this.tooltip(move |_, cx| tooltip.view(cx))
            })
            .map(|this| {
                if disabled {
                    return this.opacity(DISABLED);
                }
                this.when(!moving, |this| {
                    this.cursor_pointer()
                        .map(|this| match variant {
                            ButtonVariant::Link => this.hover(|style| style.underline()),
                            // A selected button stays pressed in while hovered.
                            _ if selected => this,
                            _ => this.hover(move |style| style.bg(hover)),
                        })
                        .active(move |style| style.bg(active))
                })
                .when_some(on_click, |this, handler| this.on_click(handler))
            })
            .key_focus(stop.as_ref(), Some(size.pick(radius::CONTROL)), window, cx);
        button.style().refine(&style);
        button
    }
}

#[cfg(test)]
#[path = "tests/button.rs"]
mod tests;
