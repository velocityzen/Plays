//! HDR's light, its curves and Dolby Vision's reshaping for the GPU: a
//! prelude for each shading language, which a shader is compiled after.
//! Each is this crate's constants, as its build script writes them, then
//! the functions of `shaders/hdr.metal` or `shaders/hdr.wgsl`: what the
//! CPU does here, on the GPU. vendor/gpui's shaders, the stream server's
//! and Picture in Picture's are compiled after them, and write none of
//! what they have again (`repeated`).

use std::collections::BTreeSet;

/// Metal's prelude, which includes Metal's standard library.
pub const METAL: &str = include_str!(concat!(env!("OUT_DIR"), "/hdr.metal"));

/// WGSL's prelude.
pub const WGSL: &str = include_str!(concat!(env!("OUT_DIR"), "/hdr.wgsl"));

/// `shader`, written in Metal, after Metal's prelude.
pub fn metal(shader: &str) -> String {
    [METAL, shader].concat()
}

/// `shader`, written in WGSL, after WGSL's prelude.
pub fn wgsl(shader: &str) -> String {
    [WGSL, shader].concat()
}

/// The names `source`, in Metal's words or WGSL's, declares at its top
/// level: its constants, functions and structs.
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

/// The names `prelude` declares that `shader` declares again: what it
/// writes again of the prelude's, which it should take from it.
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
