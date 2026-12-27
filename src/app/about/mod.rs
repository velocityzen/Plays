//! Information about Plays.
//!
//! `about` has the version, the build date, the repository, the copyright and
//! the license. `about_view` is the About window. Settings → About and the
//! command Copy Version Info use the same information.

#[allow(clippy::module_inception)]
mod about;
mod about_view;

pub use about::{LICENSE, REPOSITORY, SPONSORS, copyright, release_date, version};
pub use about_view::{AboutView, repository_link};
