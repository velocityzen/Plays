//! Reusable components, such as buttons, switches, sliders and menus.
//!
//! Most components are [`RenderOnce`](gpui::RenderOnce) elements. Create one
//! with `new`, configure it with builder methods, and add it as a child of
//! another element. The component takes its colors from the
//! [`Theme`](crate::theme::Theme) when it is drawn.
//!
//! Components that implement [`Sizable`] have three sizes: small, medium and
//! large. Medium is the default. The measures of each size are in
//! [`theme`](crate::theme).
//!
//! A modal sheet is a card over a window that blocks the rest of the window.
//! The view of a sheet stores a [`Sheet`] and uses it to draw a card from
//! [`Panel::sheet`]. The module [`name_sheet`] has a complete sheet with one
//! text field.

mod badge;
mod button;
mod card;
mod fader;
mod form;
mod icon;
mod menu_row;
mod meter;
pub mod name_sheet;
mod panel;
mod popover;
mod segmented;
mod sheet;
mod slider;
mod slider_effects;
mod slider_part;
mod slider_wave;
mod switch;
mod tooltip;

pub use badge::Badge;
pub use button::{Button, ButtonVariant};
pub use card::Card;
pub use fader::Fader;
pub use form::{FormGroup, FormRow, LabeledSlider};
pub use icon::Icon;
pub use menu_row::MenuRow;
pub use meter::Meter;
pub use panel::Panel;
pub use popover::{Dismiss, MenuFade, Popover};
pub use segmented::Segmented;
pub use sheet::Sheet;
pub use slider::{Slide, Slider, SliderEvent};
pub use slider_effects::SliderEffects;
pub use slider_part::{PartDrag, PartEnd, PartEvent};
pub use switch::Switch;
pub use tooltip::Tooltip;

use gpui::{App, ClickEvent, Styled, Window};

use crate::theme::{controls, radius};

/// The function that a component calls when it is clicked.
pub type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// The size of a component.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum ComponentSize {
    /// The small size.
    Small,
    /// The medium size, which is the default.
    #[default]
    Medium,
    /// The large size.
    Large,
}

impl ComponentSize {
    /// Returns the value for this size from a list of `[small, medium,
    /// large]`.
    ///
    /// The constants in [`theme`](crate::theme) use this order.
    pub fn pick<T: Copy>(self, values: [T; 3]) -> T {
        values[self as usize]
    }

    /// Sets the text size of an element for this size.
    ///
    /// Large has the same text size as medium. Large components only have more
    /// space around the text, as on macOS.
    pub fn text<E: Styled>(self, element: E) -> E {
        match self {
            Self::Small => element.text_xs(),
            Self::Medium | Self::Large => element.text_sm(),
        }
    }
}

/// A component that has the three sizes of [`ComponentSize`].
pub trait Sizable: Sized {
    /// Sets the size.
    fn with_size(self, size: ComponentSize) -> Self;

    /// Sets the small size.
    fn small(self) -> Self {
        self.with_size(ComponentSize::Small)
    }

    /// Sets the large size.
    fn large(self) -> Self {
        self.with_size(ComponentSize::Large)
    }
}

/// The common frame of buttons, text fields and shortcut chips.
pub trait ControlFrame: Styled + Sized {
    /// Gives the element the frame of a control of this size.
    ///
    /// This sets the height, the padding on the sides, a thin border, the
    /// corners and the text size. It also makes the element a row with
    /// vertically centered children.
    fn control_frame(self, size: ComponentSize) -> Self {
        size.text(
            self.flex()
                .items_center()
                .h(size.pick(controls::HEIGHT))
                .px(size.pick(controls::PADDING))
                .superellipse(size.pick(radius::CONTROL))
                .border_1(),
        )
    }
}

impl<T: Styled> ControlFrame for T {}
