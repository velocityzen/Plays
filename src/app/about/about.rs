//! What About says of the app: its version, the day it was built, its
//! repository and its copyright, as the build and `LICENSE` have them;
//! and where it's sponsored, which Help → Sponsor Plays opens.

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

/// The app's license, as `LICENSE` has it.
pub const LICENSE: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/LICENSE"));

/// The app's repository, `Cargo.toml`'s.
pub const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

/// Where the app is sponsored: its GitHub Sponsors page, as
/// `.github/FUNDING.yml` names it.
pub const SPONSORS: &str = "https://github.com/sponsors/velocityzen";

/// "Version 0.1.0".
pub fn version() -> &'static str {
    concat!("Version ", env!("CARGO_PKG_VERSION"))
}

/// The day the app was built, as "18 November 2026".
pub fn release_date() -> String {
    spell_date(env!("PLAYS_BUILD_DATE"))
}

/// "© 2026 2dubs LLC", from the license's copyright line.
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
