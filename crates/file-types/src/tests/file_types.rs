use std::collections::HashSet;

use super::*;

#[test]
fn each_extension_is_one_formats_in_lowercase() {
    let mut seen = HashSet::new();
    for extension in FORMATS.iter().flat_map(|format| format.extensions) {
        assert_eq!(*extension, extension.to_ascii_lowercase());
        assert!(seen.insert(extension), "{extension} is in two formats");
    }
}

#[test]
fn each_mime_type_and_type_id_is_one_formats() {
    let mut mime = HashSet::new();
    for each in FORMATS.iter().flat_map(|format| format.mime) {
        assert!(mime.insert(each), "{each} is in two formats");
    }
    let mut ids = HashSet::new();
    for id in FORMATS
        .iter()
        .filter_map(|format| format.mac)
        .map(MacType::id)
    {
        assert!(ids.insert(id), "{id} is in two formats");
    }
}

#[test]
fn an_extension_fits_on_its_icon() {
    for format in FORMATS {
        assert!(format.extension().len() <= 4, "{}", format.extension());
    }
}

#[test]
fn a_format_is_found_by_any_of_its_extensions_in_any_case() {
    assert_eq!(format_of("MKV").map(|f| f.name), Some("Matroska video"));
    assert_eq!(format_of("mpeg").map(Format::extension), Some("mpg"));
    assert_eq!(format_of("Oga").map(|f| f.kind), Some(Kind::Audio));
    assert_eq!(format_of("srt"), None);
    assert_eq!(format_of(""), None);
}

#[test]
fn what_isnt_claimed_is_only_listed() {
    let listed: Vec<_> = FORMATS.iter().filter(|f| !f.is_claimed()).collect();
    let extensions: Vec<_> = listed.iter().map(|f| f.extension()).collect();
    assert_eq!(extensions, ["gif", "vob", "alac"]);
    let names = icon_names();
    assert!(extensions.iter().all(|e| !names.contains(e)));
    assert!(names.ends_with(&["video", "audio"]));
}

#[test]
fn the_document_types_are_a_property_list_of_each_format() {
    let plist = plist::Value::from_reader_xml(macos::document_types().as_bytes()).unwrap();
    let plist = plist.as_dictionary().unwrap();
    let types = plist["CFBundleDocumentTypes"].as_array().unwrap();
    let string = |dict: &plist::Dictionary, key: &str| dict[key].as_string().unwrap().to_owned();
    let mut icons = Vec::new();
    for each in types {
        let each = each.as_dictionary().unwrap();
        assert_eq!(string(each, "CFBundleTypeRole"), "Viewer");
        if let Some(icon) = each.get("CFBundleTypeIconFile") {
            icons.push(icon.as_string().unwrap().to_owned());
            assert_eq!(string(each, "LSHandlerRank"), "Alternate");
        } else {
            assert_eq!(string(each, "LSHandlerRank"), "None");
        }
    }
    let names: Vec<_> = macos::icons().into_iter().map(|(name, _)| name).collect();
    assert_eq!(icons, names);
    let mkv = &types[icons.iter().position(|i| i == "mkv").unwrap()];
    let mkv = mkv.as_dictionary().unwrap()["LSItemContentTypes"].as_array();
    assert_eq!(mkv.unwrap()[0].as_string(), Some("org.matroska.mkv"));

    let declared = plist["UTImportedTypeDeclarations"].as_array().unwrap();
    let ogg = declared.iter().map(|d| d.as_dictionary().unwrap());
    let ogg = ogg
        .into_iter()
        .find(|d| string(d, "UTTypeIdentifier") == "org.xiph.ogg-audio")
        .unwrap();
    assert_eq!(string(ogg, "UTTypeDescription"), "Ogg audio");
    let tags = ogg["UTTypeTagSpecification"].as_dictionary().unwrap();
    let extensions = tags["public.filename-extension"].as_array().unwrap();
    let extensions: Vec<_> = extensions.iter().map(|e| e.as_string().unwrap()).collect();
    assert_eq!(extensions, ["ogg", "oga"]);
    let ape = declared.iter().map(|d| d.as_dictionary().unwrap());
    assert!(
        ape.into_iter()
            .any(|d| string(d, "UTTypeDescription") == "Monkey's Audio")
    );
}

#[test]
fn quick_look_previews_what_macos_leaves_to_it() {
    let previewed = macos::previewed();
    for extension in [
        "mkv", "webm", "avi", "flv", "wmv", "m4v", "mpg", "m2ts", "mka", "wv",
    ] {
        let id = format_of(extension).unwrap().mac.unwrap().id();
        assert!(previewed.contains(&id), "{extension}");
    }
    // macOS never asks for the first two, and TypeScript files are ts too. The
    // sounds follow the default player.
    for extension in ["mp4", "mov", "ts", "mp3", "m4a", "flac", "wav"] {
        let id = format_of(extension).unwrap().mac.unwrap().id();
        assert!(!previewed.contains(&id), "{extension}");
    }
    let unique: HashSet<_> = previewed.iter().collect();
    assert_eq!(unique.len(), previewed.len());
    // Quick Look takes no groups of types.
    assert!(
        previewed
            .iter()
            .all(|id| !["public.movie", "public.audio"].contains(id))
    );
}

#[test]
fn quick_look_previews_every_sound_with_a_type() {
    let previewed: HashSet<_> = macos::previewed().into_iter().collect();
    let followed = macos::followed();
    for format in FORMATS.iter().filter(|format| format.kind == Kind::Audio) {
        let Some(id) = format.mac.map(MacType::id) else {
            continue;
        };
        let follows = followed
            .iter()
            .any(|(each, ids)| *each == format && ids[0] == id);
        assert!(follows != previewed.contains(&id), "{}", format.name);
    }
}

#[test]
fn the_formats_that_follow_the_default_player_share_no_type() {
    let mut seen: HashSet<_> = macos::previewed().into_iter().collect();
    for (format, ids) in macos::followed() {
        assert_eq!(format.kind, Kind::Audio, "macOS keeps its videos");
        for id in ids {
            assert!(seen.insert(id), "two extensions preview {id}");
            // Quick Look takes no groups of types.
            assert_ne!(id, "public.audio");
        }
    }
}

#[test]
fn each_format_that_declares_a_type_is_previewed_or_plays_on_macos() {
    let previewed = macos::previewed();
    let left_out: Vec<_> = (FORMATS.iter())
        .filter(
            |format| matches!(format.mac, Some(MacType::Declared(id)) if !previewed.contains(&id)),
        )
        .map(Format::extension)
        .collect();
    assert_eq!(left_out, ["flac", "ogg", "opus"]);
}

#[test]
fn the_preview_types_are_a_property_list_of_their_ids() {
    let followed = macos::followed().into_iter().map(|(_, ids)| ids);
    for ids in followed.chain([macos::previewed(), Vec::new()]) {
        let plist = plist::Value::from_reader_xml(macos::preview_types(&ids).as_bytes()).unwrap();
        let types = plist.as_dictionary().unwrap()["QLSupportedContentTypes"].as_array();
        let types = types.unwrap().iter().filter_map(plist::Value::as_string);
        assert_eq!(types.collect::<Vec<_>>(), ids);
    }
}

#[test]
fn the_importer_reads_what_macos_does_not() {
    let imported: Vec<_> = macos::imported().into_iter().map(|(id, _)| id).collect();
    let id = |extension| format_of(extension).unwrap().mac.unwrap().id();
    for extension in ["mkv", "webm", "avi", "m2ts", "wmv", "mka", "ogg", "opus"] {
        assert!(imported.contains(&id(extension)), "{extension}");
    }
    // macOS reads them, and TypeScript files are ts too.
    for extension in ["mp4", "mov", "m4v", "3gp", "mpg", "ts", "mp3", "flac"] {
        assert!(!imported.contains(&id(extension)), "{extension}");
    }
    let unique: HashSet<_> = imported.iter().collect();
    assert_eq!(unique.len(), imported.len());

    let plist = plist::Value::from_reader_xml(macos::imported_types().as_bytes()).unwrap();
    let types = plist.as_dictionary().unwrap()["CFBundleDocumentTypes"].as_array();
    let [importer] = types.unwrap().as_slice() else {
        panic!("one list");
    };
    let importer = importer.as_dictionary().unwrap();
    assert_eq!(
        importer["CFBundleTypeRole"].as_string(),
        Some("MDImporter"),
        "what makes it an importer"
    );
    let types = importer["LSItemContentTypes"].as_array().unwrap();
    let types: Vec<_> = types.iter().filter_map(plist::Value::as_string).collect();
    assert_eq!(types, imported);
}

#[test]
fn get_info_has_the_rows_of_each_type_that_gets_details() {
    let schema = macos::importer_schema();
    let rows = |id: &str| -> Vec<&str> {
        let start = format!("<type name=\"{id}\">");
        let [_, after] = schema.split(&start).collect::<Vec<_>>()[..] else {
            panic!("{id} once");
        };
        let of_type = after.split("</type>").next().unwrap();
        let shown = of_type.split("<displayattrs>").nth(1).unwrap();
        let shown = shown.split("</displayattrs>").next().unwrap();
        shown.split_whitespace().collect()
    };
    for (id, kind) in macos::with_rows() {
        let rows = rows(id);
        assert!(rows.contains(&"com_2dubs_plays_audio"), "{id}");
        let film = rows.contains(&"com_2dubs_plays_video");
        assert_eq!(film, kind == Kind::Video, "{id}");
        for row in rows {
            assert!(
                schema.contains(&format!("<attribute name=\"{row}\"")),
                "{row}"
            );
        }
    }
    let types = schema.matches("<type name=").count();
    assert_eq!(types, macos::with_rows().len(), "and no other");
}

#[test]
fn details_are_written_only_into_what_macos_reads_itself() {
    let stored: Vec<_> = (FORMATS.iter())
        .filter(|format| macos::stores_details(format))
        .collect();
    let extensions: Vec<_> = stored.iter().map(|format| format.extension()).collect();
    assert_eq!(extensions, ["3gp", "m4v", "mov", "mp4", "mpg"]);
    let imported = macos::imported();
    let rows = macos::with_rows();
    for format in stored {
        let row = (format.mac.unwrap().id(), format.kind);
        assert!(rows.contains(&row), "{}", format.name);
        assert!(!imported.contains(&row), "{}: read twice", format.name);
    }
    for extension in ["mkv", "avi", "ts", "m4a", "mp3"] {
        assert!(!macos::stores_details(format_of(extension).unwrap()));
    }
}

#[test]
fn the_mime_types_are_every_formats_in_order() {
    let mime = linux::mime_types();
    assert!(
        mime.starts_with("video/3gpp;video/vnd.avi;video/x-msvideo;"),
        "{mime}"
    );
    assert!(mime.ends_with(";audio/x-ms-wma;audio/x-wavpack;"), "{mime}");
}

#[test]
fn a_desktop_file_without_mime_types_gets_them_at_the_end() {
    let desktop_file = linux::desktop_file("[Desktop Entry]\nName=Plays");
    let expected = format!(
        "[Desktop Entry]\nName=Plays\nMimeType={}\n",
        linux::mime_types()
    );
    assert_eq!(desktop_file, expected);
}

#[test]
fn a_desktop_files_mime_types_are_put_in_place_of_its_own() {
    let given = "[Desktop Entry]\nMimeType=video/mp4;\nName=Plays\n";
    let expected = format!(
        "[Desktop Entry]\nMimeType={}\nName=Plays\n",
        linux::mime_types()
    );
    assert_eq!(linux::desktop_file(given), expected);
    assert_eq!(linux::desktop_file(&expected), expected);
}

#[test]
fn each_stream_scheme_is_listed_once_in_lowercase_and_none_is_of_a_file() {
    let mut seen = HashSet::new();
    for scheme in STREAM_SCHEMES {
        assert_eq!(*scheme, scheme.to_ascii_lowercase());
        assert!(seen.insert(scheme), "{scheme} is listed twice");
    }
    for local in ["file", "pipe", "fd", "data", "concat", "subfile", "smb"] {
        assert!(!STREAM_SCHEMES.contains(&local), "{local}");
    }
}
