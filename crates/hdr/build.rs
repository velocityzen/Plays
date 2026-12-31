//! Links the static FFmpeg into this crate's tests, as Plays' build script
//! does for the app, with the `frames` feature. Writes the shaders'
//! preludes (`shaders`): the constants of `src/constants.rs` in Metal's
//! and in WGSL's words, then the functions of `shaders/hdr.metal` and
//! `shaders/hdr.wgsl`, so a constant changed here reaches every shader.

use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

#[path = "src/constants.rs"]
#[allow(dead_code, reason = "the preludes need only some of them")]
mod constants;

use constants::*;

/// The constants that are numbers, by name.
const NUMBERS: [(&str, f32); 18] = [
    ("REFERENCE_WHITE_NITS", REFERENCE_WHITE_NITS),
    ("HLG_PEAK_NITS", HLG_PEAK_NITS),
    ("HLG_GAMMA", HLG_GAMMA),
    ("TV_GAMMA", TV_GAMMA),
    ("KNEE", KNEE),
    ("PQ_PEAK_NITS", PQ_PEAK_NITS),
    ("PQ_M1", PQ_M1),
    ("PQ_M2", PQ_M2),
    ("PQ_C1", PQ_C1),
    ("PQ_C2", PQ_C2),
    ("PQ_C3", PQ_C3),
    ("HLG_A", HLG_A),
    ("HLG_B", HLG_B),
    ("HLG_C", HLG_C),
    ("DETAIL_EDGES", DETAIL_EDGES),
    ("SQUEEZE_FROM", SQUEEZE_FROM),
    ("GAMUT_INTENSITIES", GAMUT_INTENSITIES),
    ("GAMUT_HUES", GAMUT_HUES),
];

/// The constants that are vectors, by name.
const VECTORS: [(&str, [f32; 3]); 2] = [("BT2020_LUMA", BT2020_LUMA), ("BT709_LUMA", BT709_LUMA)];

/// The constants that are matrices, by name, by rows.
const MATRICES: [(&str, [[f32; 3]; 3]); 8] = [
    ("BT2020_TO_BT709", BT2020_TO_BT709),
    ("BT709_TO_BT2020", BT709_TO_BT2020),
    ("P3_TO_BT2020", P3_TO_BT2020),
    ("P3_TO_BT709", P3_TO_BT709),
    ("BT709_TO_LMS", BT709_TO_LMS),
    ("LMS_TO_BT709", LMS_TO_BT709),
    ("LMS_TO_ICTCP", LMS_TO_ICTCP),
    ("ICTCP_TO_LMS", ICTCP_TO_LMS),
];

/// The constants that are lists of numbers, by name.
const LISTS: [(&str, &[f32]); 3] = [
    ("SIX_VECTOR_HUES", &SIX_VECTOR_HUES),
    ("DETAIL_ACROSS", &DETAIL_ACROSS),
    ("DETAIL_DOWN", &DETAIL_DOWN),
];

/// How a shading language writes a constant.
struct Language {
    /// Its file of functions, and the prelude's.
    file: &'static str,
    /// What comes first.
    head: &'static str,
    /// A number, a vector and a matrix's columns, each before its name
    /// and between its name and its value; a vector, and a matrix. A
    /// list's type, its length in place of `N`, and its value's first and
    /// last, of its length too.
    number: [&'static str; 2],
    vector: [&'static str; 2],
    matrix: [&'static str; 2],
    of_vector: &'static str,
    of_matrix: &'static str,
    list: [&'static str; 2],
    of_list: [&'static str; 2],
}

const METAL: Language = Language {
    file: "hdr.metal",
    head: "#include <metal_stdlib>\nusing namespace metal;\n",
    number: ["constant float ", " = "],
    vector: ["constant float3 ", " = "],
    matrix: ["constant float3x3 ", " = "],
    of_vector: "float3",
    of_matrix: "float3x3",
    list: ["constant float ", "[N] = "],
    of_list: ["{", "}"],
};

const WGSL: Language = Language {
    file: "hdr.wgsl",
    head: "",
    number: ["const ", ": f32 = "],
    vector: ["const ", ": vec3<f32> = "],
    matrix: ["const ", ": mat3x3<f32> = "],
    of_vector: "vec3<f32>",
    of_matrix: "mat3x3<f32>",
    list: ["const ", ": array<f32, N> = "],
    of_list: ["array<f32, N>(", ")"],
};

fn main() {
    #[cfg(feature = "frames")]
    ffmpeg_link::link();
    println!("cargo::rerun-if-changed=src/constants.rs");
    let out = env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR");
    for language in [METAL, WGSL] {
        let functions = format!("shaders/{}", language.file);
        println!("cargo::rerun-if-changed={functions}");
        let functions = fs::read_to_string(&functions).expect("the shaders' functions");
        let prelude = format!("{}\n{functions}", constants_in(&language));
        fs::write(Path::new(&out).join(language.file), prelude).expect("the prelude written");
    }
}

/// The constants, as `language` writes them.
fn constants_in(language: &Language) -> String {
    let mut text = format!(
        "{}\n// HDR's constants, as crates/hdr/src/constants.rs has them: its build\n\
         // script writes them.\n",
        language.head
    );
    let vector = |v: [f32; 3]| {
        let [x, y, z] = v.map(number);
        format!("{}({x}, {y}, {z})", language.of_vector)
    };
    for (name, value) in NUMBERS {
        let [before, after] = language.number;
        writeln!(text, "{before}{name}{after}{};", number(value)).ok();
    }
    for (name, value) in VECTORS {
        let [before, after] = language.vector;
        writeln!(text, "{before}{name}{after}{};", vector(value)).ok();
    }
    for (name, rows) in MATRICES {
        let [before, after] = language.matrix;
        // Both languages make a matrix of its columns.
        let columns: [String; 3] = std::array::from_fn(|i| vector(rows.map(|row| row[i])));
        let [a, b, c] = columns;
        writeln!(
            text,
            "{before}{name}{after}{}({a}, {b}, {c});",
            language.of_matrix
        )
        .ok();
    }
    for (name, values) in LISTS {
        let length = values.len().to_string();
        let [before, after] = language.list.map(|part| part.replace('N', &length));
        let [first, last] = language.of_list.map(|part| part.replace('N', &length));
        let values: Vec<String> = values.iter().copied().map(number).collect();
        let values = values.join(", ");
        writeln!(text, "{before}{name}{after}{first}{values}{last};").ok();
    }
    text
}

/// `value` as both languages read it back: to the bit, with a point.
fn number(value: f32) -> String {
    let text = format!("{value:?}");
    if text.contains(['.', 'e']) {
        text
    } else {
        format!("{text}.0")
    }
}
