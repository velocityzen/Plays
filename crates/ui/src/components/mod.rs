//! Reusable components, one per file but for a form's parts (`form`).
//! Each is a [`RenderOnce`](gpui::RenderOnce) component set up with
//! builder methods, which picks its colors from the theme when drawn.
//! Every one but a form's parts comes in three sizes ([`Sizable`]): small,
//! medium (the default) and large, with its numbers for each in `theme`.
//! A modal sheet's view keeps a [`Sheet`] and draws its card
//! ([`Panel::sheet`]) with it. The name sheet (`name_sheet`), which has one
//! field, is a view of its own, which a window holds.

mod badge;
mod button;
mod card;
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
mod switch;
mod tooltip;

pub use badge::Badge;
pub use button::Button;
/// For the gallery, built for debugging, which picks a variant at run time.
#[cfg(debug_assertions)]
pub use button::ButtonVariant;
pub use card::Card;
pub use form::{FormGroup, FormRow, LabeledSlider};
pub use icon::Icon;
pub use menu_row::MenuRow;
pub use meter::Meter;
pub use panel::Panel;
pub use popover::{Dismiss, MenuFade, Popover};
pub use segmented::Segmented;
pub use sheet::Sheet;
pub use slider::{Slide, Slider, SliderEvent};
pub use switch::Switch;
pub use tooltip::Tooltip;

use gpui::{App, ClickEvent, Styled, Window};

use crate::theme::{controls, radius};

/// What a button runs when clicked.
pub type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// The three sizes every component comes in.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum ComponentSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl ComponentSize {
    /// This size's value out of `[small, medium, large]`, as `theme` lists
    /// them.
    pub fn pick<T: Copy>(self, values: [T; 3]) -> T {
        values[self as usize]
    }

    /// This size's text. Large is as small as medium, as on macOS, only
    /// with more room around it.
    pub fn text<E: Styled>(self, element: E) -> E {
        match self {
            Self::Small => element.text_xs(),
            Self::Medium | Self::Large => element.text_sm(),
        }
    }
}

/// A component that comes in [`ComponentSize`]s.
pub trait Sizable: Sized {
    fn with_size(self, size: ComponentSize) -> Self;

    fn small(self) -> Self {
        self.with_size(ComponentSize::Small)
    }

    fn large(self) -> Self {
        self.with_size(ComponentSize::Large)
    }
}

/// The frame buttons, text fields and hotkey chips share: their height,
/// the room on their sides, a hairline border, and corners and text for
/// their size.
pub trait ControlFrame: Styled + Sized {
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
