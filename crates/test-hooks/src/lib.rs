//! Hooks that let a test follow and control the threads of the code under
//! test.
//!
//! The code calls [`changed`] after each step that a test can wait for. It
//! counts events with a [`Count`]. Without the feature `testing`, both do
//! nothing.
//!
//! With the feature `testing`, the module `testing` contains the other side
//! for tests. A test can wait for a state, stop a thread at a gate, or read a
//! count. No test needs a time limit for this.
//!
//! A source file can also have a trait with its own hooks. [`Unhooked`] is
//! then the implementation that does nothing.

#[cfg(any(test, feature = "testing"))]
pub mod testing;

/// Tells waiting tests that something has changed. Does nothing without the
/// feature `testing`.
pub fn changed() {
    #[cfg(any(test, feature = "testing"))]
    testing::changed();
}

/// A counter that tests can read, such as the number of waiting threads.
/// Without the feature `testing`, it counts nothing.
#[cfg(not(any(test, feature = "testing")))]
pub type Count = Unhooked;
#[cfg(any(test, feature = "testing"))]
pub use testing::Count;

/// Hooks that do nothing.
#[derive(Clone, Copy, Default)]
pub struct Unhooked;

impl Counting for Unhooked {}

/// A counter for events in the code under test. By default, its methods do
/// nothing.
pub trait Counting {
    /// Adds one to the count.
    fn up(&self) {}

    /// Subtracts one from the count.
    fn down(&self) {}
}
