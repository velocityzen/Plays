//! Writes the files that macOS and Linux need to offer Plays for its formats.
//!
//! ```text
//! file-types write ICONS MIME_ICONS DOCUMENT_TYPES PREVIEW_TYPES IMPORTER \
//!     DESKTOP_FILE [--font FILE]
//! file-types iconsets ICONS FOLDER
//! file-types previews FOLDER
//! ```
//!
//! The command `write` creates these files:
//!
//! - an SVG icon for each format in the folder `ICONS`
//! - an SVG icon for each MIME type in the folder `MIME_ICONS`
//! - the document types for macOS in the file `DOCUMENT_TYPES`
//! - the types that the Quick Look extension previews in the file
//!   `PREVIEW_TYPES`
//! - the types that the Spotlight importer reads, and its schema, in the
//!   folder `IMPORTER`
//! - the MIME types in the existing desktop file `DESKTOP_FILE`
//!
//! All other SVG files in the two folders are removed. The labels on the icons
//! use the font in `FILE`, or else an installed font of the Fira family.
//!
//! The command `iconsets` reads the icons in the folder `ICONS`. It writes an
//! iconset for each document type of macOS to `FOLDER`. The macOS program
//! `iconutil` makes an `.icns` file from each iconset.
//!
//! The command `previews` writes a property list to `FOLDER` for each format
//! that has a Quick Look extension of its own. Its name is the extension of the
//! format, and it has the types that the Quick Look extension previews.

#![forbid(unsafe_code)]

mod icon;
mod iconset;

use std::fmt::Display;
use std::fs;
use std::path::Path;
use std::process::ExitCode;

use file_types::{FORMATS, Format, Kind, linux, macos};

use crate::icon::Labels;

type Result<T> = std::result::Result<T, String>;

const USAGE: &str = "usage: file-types write ICONS MIME_ICONS DOCUMENT_TYPES PREVIEW_TYPES \
                     IMPORTER DESKTOP_FILE [--font FILE]\n       file-types iconsets ICONS FOLDER\n       \
                     file-types previews FOLDER";

/// Where `write` writes: the folders of the formats' icons and the MIME
/// types', the document types, the types previewed, the importer's folder
/// and the desktop file.
struct Written<'a> {
    icons: &'a Path,
    mime_icons: &'a Path,
    document_types: &'a Path,
    preview_types: &'a Path,
    importer: &'a Path,
    desktop_file: &'a Path,
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args.as_slice() {
        [
            "write",
            icons,
            mime_icons,
            document_types,
            preview_types,
            importer,
            desktop_file,
            font @ ..,
        ] => {
            let to = Written {
                icons: Path::new(icons),
                mime_icons: Path::new(mime_icons),
                document_types: Path::new(document_types),
                preview_types: Path::new(preview_types),
                importer: Path::new(importer),
                desktop_file: Path::new(desktop_file),
            };
            match font {
                [] => write(&to, None),
                ["--font", font] => write(&to, Some(Path::new(font))),
                _ => Err(USAGE.to_owned()),
            }
        }
        ["iconsets", icons, folder] => iconsets(Path::new(icons), Path::new(folder)),
        ["previews", folder] => previews(Path::new(folder)),
        _ => Err(USAGE.to_owned()),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("file-types: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Writes the icons, the document types and the desktop file's MIME types
/// `to` where it says.
fn write(to: &Written, font: Option<&Path>) -> Result<()> {
    let labels = Labels::find(font)?;
    println!("Extensions in {}", labels.family());
    let mut icons = Vec::new();
    for format in FORMATS.iter().filter(|format| format.is_claimed()) {
        let label = format.extension().to_ascii_uppercase();
        icons.push((format.extension(), labels.icon(format.kind, Some(&label))?));
    }
    for kind in [Kind::Video, Kind::Audio] {
        icons.push((kind.name(), labels.icon(kind, None)?));
    }
    let named = |name: &str| {
        let (_, svg) = icons.iter().find(|(n, _)| *n == name).expect("an icon");
        svg.as_str()
    };
    let by_format = icons
        .iter()
        .map(|(name, svg)| (format!("{name}.svg"), svg.as_str()));
    replace_svgs(to.icons, by_format)?;
    let by_mime = linux::icons().into_iter();
    let by_mime =
        by_mime.map(|(file, format): (String, &Format)| (file, named(format.extension())));
    replace_svgs(to.mime_icons, by_mime)?;
    let document_types = to.document_types;
    fs::write(document_types, macos::document_types()).map_err(at(document_types))?;
    let preview_types = to.preview_types;
    fs::write(preview_types, macos::preview_types(&macos::previewed()))
        .map_err(at(preview_types))?;
    for (name, text) in [
        ("ImportedTypes.plist", macos::imported_types()),
        ("schema.xml", macos::importer_schema()),
    ] {
        let path = to.importer.join(name);
        fs::write(&path, text).map_err(at(&path))?;
    }
    let desktop = to.desktop_file;
    let desktop_file = fs::read_to_string(desktop).map_err(at(desktop))?;
    fs::write(desktop, linux::desktop_file(&desktop_file)).map_err(at(desktop))?;
    println!(
        "Wrote {} icons, {} for Linux's MIME types, {}, {}, {} and {}",
        icons.len(),
        linux::icons().len(),
        document_types.display(),
        preview_types.display(),
        to.importer.display(),
        desktop.display()
    );
    Ok(())
}

/// Writes `svgs`, by file name, into `folder`, in place of the SVGs there.
fn replace_svgs<'a>(folder: &Path, svgs: impl Iterator<Item = (String, &'a str)>) -> Result<()> {
    fs::create_dir_all(folder).map_err(at(folder))?;
    for entry in fs::read_dir(folder).map_err(at(folder))? {
        let path = entry.map_err(at(folder))?.path();
        if path.extension().is_some_and(|e| e == "svg") {
            fs::remove_file(&path).map_err(at(&path))?;
        }
    }
    for (name, svg) in svgs {
        let path = folder.join(name);
        fs::write(&path, svg).map_err(at(&path))?;
    }
    Ok(())
}

/// Writes the icons macOS's document types point at, from those in the
/// folder `icons`, into `folder`, each as `<name>.iconset`, drawn as its
/// kind's below the size a label can be read at.
fn iconsets(icons: &Path, folder: &Path) -> Result<()> {
    let read = |name: &str| {
        let svg = icons.join(format!("{name}.svg"));
        fs::read_to_string(&svg).map_err(at(&svg))
    };
    for (name, kind) in macos::icons() {
        let iconset = folder.join(format!("{name}.iconset"));
        iconset::write(&iconset, &read(name)?, &read(kind.name())?)?;
    }
    Ok(())
}

/// Writes the types of each Quick Look extension that Plays switches on and off
/// into `folder`, each as `<extension>.plist`.
fn previews(folder: &Path) -> Result<()> {
    fs::create_dir_all(folder).map_err(at(folder))?;
    for (format, ids) in macos::followed() {
        let path = folder.join(format!("{}.plist", format.extension()));
        fs::write(&path, macos::preview_types(&ids)).map_err(at(&path))?;
    }
    Ok(())
}

/// An error about `path`, saying so.
fn at<E: Display>(path: &Path) -> impl FnOnce(E) -> String {
    move |error| format!("{}: {error}", path.display())
}
