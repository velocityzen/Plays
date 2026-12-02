//! About Plays: its name, version, the day it was built, its repository
//! and its copyright (`about`), which the About window shows with the
//! app's icon (`about_view`), as Settings → About and Copy Version Info do.

#[allow(clippy::module_inception)]
mod about;
mod about_view;

#[cfg(test)]
pub use about::REPOSITORY;
pub use about::{LICENSE, copyright, release_date, version};
pub use about_view::{AboutView, repository_link};
