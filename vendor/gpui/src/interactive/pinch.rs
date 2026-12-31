//! Plays: two fingers on a touchpad that go apart or together.

use std::ops::Deref;

use crate::{
    InputEvent, Modifiers, MouseEvent, Pixels, PlatformInput, Point, TouchPhase, seal::Sealed,
};

/// A pinch on a touchpad, from the platform.
#[derive(Clone, Debug, Default)]
pub struct PinchEvent {
    /// The position of the mouse on the window.
    pub position: Point<Pixels>,

    /// How much the fingers went apart since the last event: 0.1 makes what
    /// is under them a tenth larger, and what is below 0 makes it smaller.
    pub delta: f32,

    /// The modifiers that were held down as the fingers moved.
    pub modifiers: Modifiers,

    /// Where in the pinch the fingers are.
    pub phase: TouchPhase,
}

impl Sealed for PinchEvent {}
impl InputEvent for PinchEvent {
    fn to_platform_input(self) -> PlatformInput {
        PlatformInput::Pinch(self)
    }
}
impl MouseEvent for PinchEvent {}

impl Deref for PinchEvent {
    type Target = Modifiers;

    fn deref(&self) -> &Self::Target {
        &self.modifiers
    }
}
