//! Descriptions of the formats for macOS.
//!
//! The property list of an app contains its document types. Finder offers the
//! app for files of these types, and shows their icons. The property list also
//! declares the type identifiers that macOS does not always know.
//!
//! The Quick Look extension has a list of its own, with the types that it
//! previews. Each sound format that macOS previews too has a small extension of
//! its own, which Plays switches on and off. The Spotlight importer has a list
//! with the types that it reads, and a schema with the rows that Finder's Get
//! Info shows for them, and for the files that Plays writes the details into.

use std::fmt::Write;

use crate::{FORMATS, Format, Kind, MacType, format_of};

/// Returns the names of the icons for the document types, with the kind of
/// each format.
///
/// Each name is the name of an `.icns` file in the resources of the app,
/// without the extension. The last two are `video` and `audio`. They are for
/// files whose type identifier comes from another app.
pub fn icons() -> Vec<(&'static str, Kind)> {
    FORMATS
        .iter()
        .filter(|format| format.mac.is_some())
        .map(|format| (format.extension(), format.kind))
        .chain([Kind::Video, Kind::Audio].map(|kind| (kind.name(), kind)))
        .collect()
}

/// Returns the document types and the declared type identifiers as an XML
/// property list.
///
/// The document types also include all other video files, all other audio
/// files, and folders. Merge the result into the `Info.plist` of the app.
pub fn document_types() -> String {
    let mut plist = String::from(HEADER);
    plist.push_str("\t<key>CFBundleDocumentTypes</key>\n\t<array>\n");
    for format in FORMATS {
        if let Some(mac) = format.mac {
            document(&mut plist, format.name, mac.id(), Some(format.extension()));
        }
    }
    document(
        &mut plist,
        "Video",
        "public.movie",
        Some(Kind::Video.name()),
    );
    document(
        &mut plist,
        "Audio",
        "public.audio",
        Some(Kind::Audio.name()),
    );
    document(&mut plist, "Folder", "public.folder", None);
    plist.push_str("\t</array>\n");
    plist.push_str("\t<key>UTImportedTypeDeclarations</key>\n\t<array>\n");
    for format in FORMATS {
        if let Some(MacType::Declared(id)) = format.mac {
            declaration(&mut plist, format, id);
        }
    }
    plist.push_str("\t</array>\n</dict>\n</plist>\n");
    plist
}

/// The formats that the Quick Look extension previews, by extension, with the
/// type identifiers that other apps declare for them.
///
/// macOS cannot preview most of these formats, or only some of the files. It
/// can play the others, but not with the colors of Plays. It asks the
/// extension only for the exact identifiers, so the identifiers of the other
/// apps are necessary: if such an app is installed, its files have them.
///
/// Three video formats are left out. macOS always shows MP4 and QuickTime
/// movies itself, and never asks an extension. The extension `ts` is also the
/// one of TypeScript source files, which have the same type identifier.
const PREVIEWED: &[(&str, &[&str])] = &[
    ("3gp", &[]),
    // macOS plays few of the codecs that these files have.
    ("avi", &["io.iina.avi"]),
    ("flv", &["io.iina.flash"]),
    ("m2ts", &[]),
    ("m4v", &[]),
    ("mkv", &["com.firecore.fileformat.mkv", "io.iina.mkv"]),
    ("mpg", &[]),
    ("mxf", &[]),
    ("ogv", &["io.iina.ogg-video"]),
    ("vob", &["io.iina.vob"]),
    ("webm", &["io.iina.webm"]),
    ("wmv", &["io.iina.wmv"]),
    ("ape", &["io.iina.ape"]),
    ("mka", &["io.iina.mka"]),
    ("weba", &[]),
    ("wma", &["io.iina.wma"]),
    ("wv", &["io.iina.wv"]),
];

/// The sound formats that macOS previews as well, by extension, with the type
/// identifiers that other apps declare for them.
///
/// Plays previews them only if it is their default player. Quick Look decides
/// from its list alone which extension it asks, and an extension cannot give a
/// file back to macOS. So each of these formats has an extension of its own.
const FOLLOWED: &[(&str, &[&str])] = &[
    ("aac", &["io.iina.aac"]),
    ("aiff", &["io.iina.aiff"]),
    ("flac", &["io.iina.flac"]),
    ("m4a", &[]),
    ("m4b", &[]),
    ("mp2", &["com.apple.music.mp2", "io.iina.mpeg-audio"]),
    ("mp3", &[]),
    ("ogg", &["io.iina.ogg-audio"]),
    ("opus", &["io.iina.opus"]),
    ("wav", &["io.iina.wav"]),
];

/// Returns the type identifiers of the files that the Quick Look extension
/// previews, whatever their default player is. macOS previews the files of all
/// other formats itself, except for the [followed] ones.
pub fn previewed() -> Vec<&'static str> {
    PREVIEWED
        .iter()
        .flat_map(|(extension, others)| ids(extension, others))
        .collect()
}

/// Returns the formats that Plays previews only if it is their default player,
/// each with the type identifiers of its files.
pub fn followed() -> Vec<(&'static Format, Vec<&'static str>)> {
    FOLLOWED
        .iter()
        .filter_map(|(extension, others)| Some((format_of(extension)?, ids(extension, others))))
        .collect()
}

/// The type identifiers of the format of `extension`: its own, and `others`.
fn ids(extension: &str, others: &[&'static str]) -> Vec<&'static str> {
    let own = format_of(extension).and_then(|format| format.mac);
    let own = own.map(MacType::id).into_iter();
    own.chain(others.iter().copied()).collect()
}

/// Returns the types `ids` that a Quick Look extension previews as an XML
/// property list.
///
/// Merge the result into the `NSExtensionAttributes` in the `Info.plist` of
/// the extension.
pub fn preview_types(ids: &[&str]) -> String {
    let mut plist = String::from(PREVIEW_HEADER);
    list(&mut plist, 1, "QLSupportedContentTypes", ids);
    plist.push_str("</dict>\n</plist>\n");
    plist
}

/// The video formats whose files macOS reads for Spotlight itself. It never asks
/// another importer for them, so they get the rows of Plays in another way:
/// Plays writes the details into the files.
const READ_BY_MACOS: &[&str] = &["3gp", "m4v", "mov", "mp4", "mpg"];

/// The formats that macOS previews as Plays does, but does not read for
/// Spotlight.
const ONLY_IMPORTED: &[&str] = &["mp2", "ogg", "opus"];

/// Returns the type identifiers of the files that the Spotlight importer reads,
/// and the kind of each one. macOS reads the files of all other formats itself.
///
/// The extension `ts` is left out here too, for the TypeScript source files.
pub fn imported() -> Vec<(&'static str, Kind)> {
    PREVIEWED
        .iter()
        .filter(|(extension, _)| !READ_BY_MACOS.contains(extension))
        .copied()
        .chain(ONLY_IMPORTED.iter().map(|extension| (*extension, &[][..])))
        .filter_map(|(extension, others)| Some((format_of(extension)?, others)))
        .flat_map(|(format, others)| {
            let own = format.mac.map(MacType::id);
            own.into_iter()
                .chain(others.iter().copied())
                .map(|id| (id, format.kind))
        })
        .collect()
}

/// Returns `true` if Plays can write the details of a file of this `format` into
/// the file, for Finder's Get Info.
pub fn stores_details(format: &Format) -> bool {
    READ_BY_MACOS.contains(&format.extension())
}

/// Returns the type identifiers of the files that have the rows of Plays in Get
/// Info, and the kind of each one: those that the importer reads, and those that
/// Plays writes the details into.
pub fn with_rows() -> Vec<(&'static str, Kind)> {
    let stored = FORMATS.iter().filter(|format| stores_details(format));
    let stored = stored.filter_map(|format| Some((format.mac?.id(), format.kind)));
    imported().into_iter().chain(stored).collect()
}

/// Returns the types that the Spotlight importer reads as an XML property list.
///
/// Merge the result into the `Info.plist` of the importer.
pub fn imported_types() -> String {
    let mut plist = String::from(IMPORTED_HEADER);
    plist.push_str("\t<key>CFBundleDocumentTypes</key>\n\t<array>\n\t\t<dict>\n");
    entry(&mut plist, 3, "CFBundleTypeRole", "MDImporter");
    let ids: Vec<_> = imported().into_iter().map(|(id, _)| id).collect();
    list(&mut plist, 3, "LSItemContentTypes", &ids);
    plist.push_str("\t\t</dict>\n\t</array>\n</dict>\n</plist>\n");
    plist
}

const IMPORTED_HEADER: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<!-- Written by script/file-types from crates/file-types; merged into the
     Spotlight importer's Info.plist by script/bundle-macos.

     The files whose details Finder's Get Info shows from Plays. Spotlight
     takes only exact type IDs, so other apps' are here. -->
<plist version="1.0">
<dict>
"#;

/// The rows of Get Info that the Spotlight importer adds, in their order: the
/// attribute, its type, and whether the files of a sound format have it too.
const ROWS: &[(&str, &str, bool)] = &[
    ("com_2dubs_plays_video", "CFString", false),
    ("com_2dubs_plays_hdr", "CFString", false),
    ("com_2dubs_plays_audio", "CFString", true),
    ("com_2dubs_plays_subtitles", "CFString", false),
    ("com_2dubs_plays_chapters", "CFNumber", true),
    ("com_2dubs_plays_container", "CFString", true),
];

/// Returns the schema of the Spotlight importer: the attributes that it adds to
/// those of macOS, and which of them Finder shows for each type.
///
/// A type has the rows of the types it belongs to as well, such as
/// `public.movie`. macOS defines those itself, and takes no second definition,
/// so each type [with rows](with_rows) has one here.
pub fn importer_schema() -> String {
    let mut schema = String::from(SCHEMA_HEADER);
    schema.push_str("\t<attributes>\n");
    for (name, kind, _) in ROWS {
        let _ = writeln!(
            schema,
            "\t\t<attribute name=\"{name}\" multivalued=\"false\" type=\"{kind}\"/>"
        );
    }
    schema.push_str("\t</attributes>\n\t<types>\n");
    for (id, kind) in with_rows() {
        let _ = writeln!(schema, "\t\t<type name=\"{id}\">");
        for list in ["allattrs", "displayattrs"] {
            let _ = writeln!(schema, "\t\t\t<{list}>");
            for (name, _, of_sound) in ROWS {
                if *of_sound || kind == Kind::Video {
                    let _ = writeln!(schema, "\t\t\t\t{name}");
                }
            }
            let _ = writeln!(schema, "\t\t\t</{list}>");
        }
        schema.push_str("\t\t</type>\n");
    }
    schema.push_str("\t</types>\n</schema>\n");
    schema
}

const SCHEMA_HEADER: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!-- Written by script/file-types from crates/file-types.

     What Plays says about a file, besides what macOS defines
     (crates/finder-details/src/attributes.rs). Finder's Get Info shows the
     attributes under displayattrs. Their names are in en.lproj/schema.strings.

     The importer does not read the last types, which macOS keeps for itself:
     Plays writes the values into those files. -->
<schema version="1.0" xmlns="http://www.apple.com/metadata"
	xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"
	xsi:schemaLocation="http://www.apple.com/metadata file:///System/Library/Frameworks/CoreServices.framework/Frameworks/Metadata.framework/Resources/MetadataSchema.xsd">
"#;

const PREVIEW_HEADER: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<!-- Written by script/file-types from crates/file-types; merged into the
     Quick Look extension's Info.plist by script/bundle-macos.

     The files the space key in Finder previews with Plays. Quick Look takes
     only exact type IDs, so other apps' are here. MP4 and QuickTime movies
     are left out: macOS always shows them itself and asks no extension. -->
<plist version="1.0">
<dict>
"#;

const HEADER: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<!-- Written by script/file-types from crates/file-types; merged into
     Info.plist by script/bundle-macos.

     What Finder can open with Plays, and what can be dropped on its Dock
     icon, each with the icon a file gets when Plays is its default player.
     Alternate: Plays shows up under Open With without becoming the default.
     Video and Audio take the formats whose type ID is another app's.
     Folders can only be dropped (rank None).

     Then the type IDs macOS may not know. Imported, so a declaration from
     the system or another app wins where there is one. -->
<plist version="1.0">
<dict>
"#;

/// A document type of `id`, with the icon `icon` (none for folders, which
/// can only be dropped).
fn document(plist: &mut String, name: &str, id: &str, icon: Option<&str>) {
    let rank = if icon.is_some() { "Alternate" } else { "None" };
    plist.push_str("\t\t<dict>\n");
    entry(plist, 3, "CFBundleTypeName", name);
    if let Some(icon) = icon {
        entry(plist, 3, "CFBundleTypeIconFile", icon);
    }
    entry(plist, 3, "CFBundleTypeRole", "Viewer");
    entry(plist, 3, "LSHandlerRank", rank);
    list(plist, 3, "LSItemContentTypes", &[id]);
    plist.push_str("\t\t</dict>\n");
}

/// The declaration of `id`, the type ID of `format`.
fn declaration(plist: &mut String, format: &Format, id: &str) {
    let conforms = match format.kind {
        Kind::Video => "public.movie",
        Kind::Audio => "public.audio",
    };
    plist.push_str("\t\t<dict>\n");
    entry(plist, 3, "UTTypeIdentifier", id);
    entry(plist, 3, "UTTypeDescription", format.name);
    list(plist, 3, "UTTypeConformsTo", &[conforms]);
    plist.push_str("\t\t\t<key>UTTypeTagSpecification</key>\n\t\t\t<dict>\n");
    list(plist, 4, "public.filename-extension", format.extensions);
    list(plist, 4, "public.mime-type", format.mime);
    plist.push_str("\t\t\t</dict>\n\t\t</dict>\n");
}

// Nothing in the formats needs escaping in XML: the property list test
// reads it back.
fn entry(plist: &mut String, depth: usize, key: &str, value: &str) {
    let tabs = "\t".repeat(depth);
    writeln!(
        plist,
        "{tabs}<key>{key}</key>\n{tabs}<string>{value}</string>"
    )
    .unwrap();
}

fn list(plist: &mut String, depth: usize, key: &str, values: &[&str]) {
    let tabs = "\t".repeat(depth);
    writeln!(plist, "{tabs}<key>{key}</key>\n{tabs}<array>").unwrap();
    for value in values {
        writeln!(plist, "{tabs}\t<string>{value}</string>").unwrap();
    }
    writeln!(plist, "{tabs}</array>").unwrap();
}
