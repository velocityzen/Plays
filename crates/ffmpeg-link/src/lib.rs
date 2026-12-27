//! Links the static FFmpeg libraries into a program, from a build script.
//!
//! The script `script/build-ffmpeg` builds FFmpeg as static libraries. They
//! need more libraries: dav1d, zlib, iconv, and the frameworks of macOS or the
//! OpenSSL and hardware libraries of Linux. The crate `ffmpeg-sys-next` links
//! only FFmpeg itself. This crate reads the rest from the `pkg-config` files
//! of FFmpeg.
//!
//! Call [`link()`] from the build script of each package whose programs or
//! tests use FFmpeg. Cargo passes linker arguments only to the package whose
//! build script prints them.
//!
//! # Examples
//!
//! In the `main` function of `build.rs`:
//!
//! ```no_run
//! ffmpeg_link::link();
//! ```

use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// FFmpeg's libraries Plays uses, each before the ones it uses, the
/// order GNU ld needs.
const LIBRARIES: [&str; 5] = ["avformat", "avcodec", "swscale", "swresample", "avutil"];

/// Prints the instructions that tell Cargo how to link FFmpeg.
///
/// The environment variable `FFMPEG_DIR` is the folder of the FFmpeg build. If
/// it is not set, or if the folder contains shared libraries,
/// `ffmpeg-sys-next` does all the work.
///
/// The linker arguments also include the runtime library of the C compiler,
/// which FFmpeg needs. The variable `CC` can name another compiler than `cc`.
///
/// # Panics
///
/// Panics, which stops the build, in these cases:
///
/// - `FFMPEG_DIR` does not contain FFmpeg.
/// - FFmpeg was built without one of the patches in `script/ffmpeg-patches`.
/// - A `pkg-config` file of FFmpeg cannot be read.
/// - The C compiler does not run, or its runtime library is missing.
pub fn link() {
    println!("cargo:rerun-if-env-changed=FFMPEG_DIR");
    let Some(dir) = env::var_os("FFMPEG_DIR").map(PathBuf::from) else {
        // ffmpeg-sys-next finds FFmpeg with pkg-config, which links it all.
        return;
    };
    let lib = dir.join("lib");
    println!("cargo:rerun-if-changed={}", lib.join("pkgconfig").display());
    if !dir.join("include/libavcodec/avcodec.h").exists() {
        panic!(
            "FFmpeg isn't in {}: build it with script/build-ffmpeg",
            dir.display()
        );
    }
    // Shared libraries bring what they need with them.
    let shared = ["libavcodec.dylib", "libavcodec.so"]
        .iter()
        .any(|name| lib.join(name).exists());
    if shared || !lib.join("libavcodec.a").exists() {
        return;
    }
    let patches = patches_folder();
    println!("cargo:rerun-if-changed={}", patches.display());
    let listed = fs::read_to_string(dir.join("patches")).unwrap_or_default();
    if let Some(patch) = unapplied(&patches, &listed).first() {
        panic!(
            "FFmpeg in {} is built without {patch}: build it again with script/build-ffmpeg",
            dir.display()
        );
    }

    let apple = env::var("CARGO_CFG_TARGET_VENDOR").as_deref() == Ok("apple");
    let mut args: Vec<Vec<String>> = Vec::new();
    for name in LIBRARIES {
        args.extend(libs(&lib.join(format!("pkgconfig/lib{name}.pc")), &dir));
    }
    // Each argument where it last appears, after everything that needs it.
    let mut seen = Vec::new();
    for arg in args.into_iter().rev() {
        if !seen.contains(&arg) {
            seen.push(arg);
        }
    }
    seen.reverse();
    for arg in seen.into_iter().filter(|arg| passed(arg, apple)) {
        for part in arg {
            println!("cargo:rustc-link-arg={part}");
        }
    }
    link_compiler_runtime();
}

/// Where script/build-ffmpeg keeps the patches it applies to FFmpeg.
fn patches_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../script/ffmpeg-patches")
}

/// The patches in `patches` that `listed`, the list script/build-ffmpeg
/// writes of those it applied, leaves out: FFmpeg built before they came,
/// which has the bugs they fix.
fn unapplied(patches: &Path, listed: &str) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(patches)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".patch"))
        .filter(|name| !listed.lines().any(|line| line == name))
        .collect();
    names.sort();
    names
}

/// Whether one of FFmpeg's link arguments goes to the linker. Link arguments
/// go after every library on the command line, so GNU ld links FFmpeg's
/// libraries again, in order, then what they need. Apple's linker doesn't
/// mind the order, and warns about libraries given twice, as FFmpeg's are
/// and libSystem's math would be. `-pthread` goes to neither: Rust links
/// threads itself, with `-nodefaultlibs`, which leaves `-pthread` nothing to
/// do, and clang warns that it went unused.
fn passed(arg: &[String], apple: bool) -> bool {
    let ffmpeg = LIBRARIES.iter().any(|name| arg == [format!("-l{name}")]);
    let math = arg == ["-lm"];
    arg != ["-pthread"] && !(apple && (ffmpeg || math))
}

/// The C compiler's runtime library, which FFmpeg and dav1d call into: on
/// macOS clang's, for `__builtin_available` checking the macOS version, and
/// on Linux libgcc, for the atomics GCC builds as calls on ARM64. The
/// compiler links it itself, but Rust links with `-nodefaultlibs`, so name it
/// here, after the libraries that need it. The compiler is `CC`'s, if it's
/// set, and the library is looked for again when an update of the compiler
/// replaces or moves it.
fn link_compiler_runtime() {
    println!("cargo:rerun-if-env-changed=CC");
    let compiler = env::var("CC").unwrap_or_else(|_| "cc".into());
    let runtime = runtime_library(&compiler);
    println!("cargo:rerun-if-changed={}", runtime.display());
    println!("cargo:rustc-link-arg={}", runtime.display());
}

/// Where `compiler` keeps its runtime library. `compiler` is a command, as
/// `CC` may be: the compiler with arguments, or behind a wrapper such as
/// `ccache clang`.
fn runtime_library(compiler: &str) -> PathBuf {
    let mut words = compiler.split_whitespace();
    let program = words.next().unwrap_or("cc");
    let output = Command::new(program)
        .args(words)
        .arg("-print-libgcc-file-name")
        .output()
        .unwrap_or_else(|err| panic!("running {compiler}: {err}"));
    let runtime = String::from_utf8_lossy(&output.stdout);
    let runtime = PathBuf::from(runtime.trim());
    if !runtime.is_file() {
        panic!(
            "{compiler}'s runtime library isn't at {}",
            runtime.display()
        );
    }
    runtime
}

/// The linker arguments a pkg-config file gives in `Libs` and `Libs.private`,
/// its variables filled in, with `-framework` and its name kept together.
/// The file names the folder FFmpeg was built in, which may have moved since,
/// so paths in that folder are taken to be in `prefix` instead.
fn libs(path: &Path, prefix: &Path) -> Vec<Vec<String>> {
    let text =
        fs::read_to_string(path).unwrap_or_else(|err| panic!("reading {}: {err}", path.display()));
    let prefix = prefix.to_string_lossy();
    let mut built_in: Option<String> = None;
    let mut variables = HashMap::new();
    let mut args: Vec<Vec<String>> = Vec::new();
    for line in text.lines() {
        let Some(split) = line.find([':', '=']) else {
            continue;
        };
        let (key, value) = (line[..split].trim(), line[split + 1..].trim());
        let mut value = expand(value, &variables);
        if let Some(built_in) = &built_in {
            value = value.replace(built_in.as_str(), &prefix);
        }
        if line[split..].starts_with('=') {
            if key == "prefix" {
                built_in = Some(std::mem::replace(&mut value, prefix.to_string()));
            }
            variables.insert(key.to_owned(), value);
        } else if key == "Libs" || key == "Libs.private" {
            let mut words = value.split_whitespace();
            while let Some(word) = words.next() {
                let mut arg = vec![word.to_owned()];
                if word == "-framework" {
                    arg.extend(words.next().map(str::to_owned));
                }
                args.push(arg);
            }
        }
    }
    args
}

/// `value` with each `${name}` replaced by that variable.
fn expand(value: &str, variables: &HashMap<String, String>) -> String {
    let mut expanded = String::new();
    let mut rest = value;
    while let Some(start) = rest.find("${") {
        let Some(length) = rest[start..].find('}') else {
            break;
        };
        expanded.push_str(&rest[..start]);
        let name = &rest[start + 2..start + length];
        expanded.push_str(variables.get(name).map_or("", String::as_str));
        rest = &rest[start + length + 1..];
    }
    expanded.push_str(rest);
    expanded
}

#[cfg(test)]
#[path = "tests/ffmpeg_link.rs"]
mod tests;
