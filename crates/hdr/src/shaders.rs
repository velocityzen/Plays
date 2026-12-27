//! The functions of this crate for shaders, in Metal and in WGSL.
//!
//! Each language has a prelude, which is source code to compile in front of a
//! shader. It has the constants of this crate, and functions for signal
//! curves, tone curves and Dolby Vision. The functions do the same on the GPU
//! as this crate does on the CPU.
//!
//! Use [`metal()`] or [`wgsl()`] to put the prelude in front of a shader. A
//! shader must not declare a name of the prelude again. [`repeated`] finds
//! such names.

use std::collections::BTreeSet;

/// The prelude for Metal, which includes the Metal standard library.
pub const METAL: &str = include_str!(concat!(env!("OUT_DIR"), "/hdr.metal"));

/// The prelude for WGSL.
pub const WGSL: &str = include_str!(concat!(env!("OUT_DIR"), "/hdr.wgsl"));

/// Returns a Metal shader with the prelude in front of it.
pub fn metal(shader: &str) -> String {
    [METAL, shader].concat()
}

/// Returns a WGSL shader with the prelude in front of it.
pub fn wgsl(shader: &str) -> String {
    [WGSL, shader].concat()
}

/// Returns the names of the constants, functions and structs at the top level
/// of `source`.
///
/// The source is Metal or WGSL. The function ignores lines that start with
/// whitespace.
pub fn declared(source: &str) -> BTreeSet<&str> {
    let identifier = |name: &str| {
        name.starts_with(|c: char| c.is_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_alphanumeric() || c == '_')
    };
    source
        .lines()
        .filter(|line| !line.starts_with(char::is_whitespace))
        .filter_map(|line| {
            let head = line.split(['(', '=', '{', ':', ';', '[']).next()?;
            let mut words = head.split_whitespace();
            let first = words.next()?;
            if first.starts_with(['/', '#', '@']) || first == "using" {
                return None;
            }
            words.last().filter(|name| identifier(name))
        })
        .collect()
}

/// Returns the names that both `shader` and `prelude` declare at their top
/// level.
///
/// The shader must take them from the prelude instead.
pub fn repeated<'a>(shader: &'a str, prelude: &str) -> Vec<&'a str> {
    let ours = declared(prelude);
    declared(shader)
        .into_iter()
        .filter(|name| ours.contains(name))
        .collect()
}

#[cfg(test)]
#[path = "tests/shaders.rs"]
mod tests;
