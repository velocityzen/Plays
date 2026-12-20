//! gpui's shaders, which Plays changes too: those for Linux, which nothing
//! building on macOS reads, gpui's build script only parses on Linux, and
//! the GPU's driver takes only valid ones; and HDR's light and curves in
//! them, both Metal's and WGSL's, which are the hdr crate's prelude's
//! alone.

use std::path::Path;

use naga::valid::{Capabilities, ValidationFlags, Validator};

/// How gpui's build script puts the shaders' `#include` lines in place.
#[path = "../../vendor/gpui/build/includes.rs"]
mod includes;

/// The fork's shader at `path`, from its folder, with the files its
/// `#include` lines name in their place, as gpui's build puts them.
fn shader(path: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("vendor/gpui/src")
        .join(path);
    includes::expand(&path)
}

/// Valid as Blade, gpui's renderer there, takes them, after the hdr
/// crate's prelude as its renderer compiles them: their bindings are set
/// as its pipelines are made, and it asks for no more of the GPU.
#[test]
fn gpuis_shaders_for_linux_are_valid() {
    let source = ::hdr::shaders::wgsl(&shader("platform/blade/shaders.wgsl"));
    let module = naga::front::wgsl::parse_str(&source)
        .unwrap_or_else(|err| panic!("{}", err.emit_to_string(&source)));
    Validator::new(
        ValidationFlags::all() ^ ValidationFlags::BINDINGS,
        Capabilities::empty(),
    )
    .validate(&module)
    .unwrap_or_else(|err| panic!("{}", err.emit_to_string(&source)));
}

/// gpui's shaders take HDR's light and curves from the hdr crate's
/// prelude, which they're compiled after, and write none of it again.
#[test]
fn gpuis_shaders_take_hdr_from_the_prelude_alone() {
    use ::hdr::shaders::{METAL, WGSL, repeated};
    let metal = shader("platform/mac/shaders.metal");
    let wgsl = shader("platform/blade/shaders.wgsl");
    assert_eq!(repeated(&metal, METAL), Vec::<&str>::new(), "Metal's");
    assert_eq!(repeated(&wgsl, WGSL), Vec::<&str>::new(), "WGSL's");
    for shader in [&metal, &wgsl] {
        assert!(shader.contains("tone_mapped(") && shader.contains("pq_to_nits("));
    }
    assert!(metal.contains("dovi_light("));
}
