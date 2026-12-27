//! The texts about the app: the version, the build date, the repository, the
//! copyright, and the page for sponsors.
//!
//! They come from the build and from the file `LICENSE`.

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// The text of the license, from the file `LICENSE`.
pub const LICENSE: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/LICENSE"));

/// The URL of the source code repository, from `Cargo.toml`.
pub const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

/// The URL of the page for sponsors, which Help → Sponsor Plays opens.
/// `.github/FUNDING.yml` has the same page.
pub const SPONSORS: &str = "https://github.com/sponsors/velocityzen";

/// Returns the version for the user, such as "Version 0.1.0".
pub fn version() -> &'static str {
    concat!("Version ", env!("CARGO_PKG_VERSION"))
}

/// Returns the date of the build, such as "18 November 2026".
pub fn release_date() -> String {
    spell_date(env!("PLAYS_BUILD_DATE"))
}

/// Returns the copyright line, such as "© 2026 2dubs LLC", from the license.
pub fn copyright() -> String {
    copyright_in(LICENSE).unwrap_or_default()
}

/// The copyright `license` says, as "© 2026 2dubs LLC".
fn copyright_in(license: &str) -> Option<String> {
    license.lines().find_map(|line| {
        let holder = line.trim().strip_prefix("Copyright (c) ")?;
        Some(format!("© {holder}"))
    })
}

/// "2026-11-18" as "18 November 2026"; as it is if it isn't a date.
fn spell_date(date: &str) -> String {
    let mut parts = date.split('-').map(str::parse::<usize>);
    match (parts.next(), parts.next(), parts.next()) {
        (Some(Ok(year)), Some(Ok(month @ 1..=12)), Some(Ok(day))) => {
            format!("{day} {} {year}", MONTHS[month - 1])
        }
        _ => date.to_owned(),
    }
}

#[cfg(test)]
#[path = "tests/about.rs"]
mod tests;
