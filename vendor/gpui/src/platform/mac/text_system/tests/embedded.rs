//! Plays: fonts added from bytes of their own, with fonts macOS has. With
//! none of them here, each test says so and checks nothing.

use std::borrow::Cow;

use super::*;
use crate::{FontId, MacTextSystem, PlatformTextSystem, font};

const TIMES: &str = "/System/Library/Fonts/Times.ttc";
const ARIAL_BOLD: &str = "/System/Library/Fonts/Supplemental/Arial Bold.ttf";

/// The bytes of the font file at `path`, or `None`, saying so, if there is
/// none.
fn bytes(path: &str) -> Option<Vec<u8>> {
    let bytes = std::fs::read(path).ok();
    if bytes.is_none() {
        eprintln!("skipped: no {path} here");
    }
    bytes
}

/// A text system with the fonts at `path` added from bytes of their own.
fn added(path: &str) -> Option<(MacTextSystem, Vec<u8>)> {
    let bytes = bytes(path)?;
    let system = MacTextSystem::new();
    system.add_fonts(vec![Cow::Owned(bytes.clone())]).unwrap();
    Some((system, bytes))
}

/// Each font of a collection is added, copied out of it as a font of its
/// own, by its family and its PostScript name: Times's have no full names
/// in Microsoft name records, which libass reads. Added again, as the same
/// bytes or as those of fonts of the same PostScript names, none are.
#[test]
fn each_font_of_a_collection_is_added_once_copied_out_of_it() {
    let Some((system, bytes)) = added(TIMES) else {
        return;
    };
    let names = |system: &MacTextSystem| {
        let state = system.0.read();
        for font in &state.embedded {
            assert_eq!(font.families.as_slice(), ["Times"]);
            let Handle::Memory { bytes, font_index } = &font.handle else {
                panic!("{:?}", font.handle);
            };
            assert_eq!(*font_index, 0);
            assert_eq!(bytes[..4], [0, 1, 0, 0], "a font of its own");
        }
        let names = state.embedded.iter().map(|font| font.names.to_vec());
        names.collect::<Vec<_>>()
    };
    let first = names(&system);
    let postscript = [
        "Times-Roman",
        "Times-Bold",
        "Times-Italic",
        "Times-BoldItalic",
    ];
    assert_eq!(first, postscript.map(|name| vec![name.to_owned()]));
    assert_eq!(&bytes[..4], b"ttcf");
    system.add_fonts(vec![Cow::Owned(bytes.clone())]).unwrap();
    let mut changed = bytes;
    changed.push(0);
    system.add_fonts(vec![Cow::Owned(changed)]).unwrap();
    assert_eq!(names(&system), first);
}

/// A family is found among them by its name, in any case, then by a full
/// or PostScript name, as libass finds fonts. A name none has isn't found.
#[test]
fn a_family_is_found_by_its_name_in_any_case_else_a_full_or_postscript_name() {
    let Some(bytes) = bytes(TIMES).zip(bytes(ARIAL_BOLD)) else {
        return;
    };
    let system = MacTextSystem::new();
    let fonts = vec![Cow::Owned(bytes.0), Cow::Owned(bytes.1)];
    system.add_fonts(fonts).unwrap();
    let state = system.0.read();
    let found = |name: &str| {
        state
            .embedded_family(name)
            .map(|family| family.fonts().len())
    };
    assert_eq!(found("Times").unwrap(), 4);
    assert_eq!(found("tIMES").unwrap(), 4);
    assert_eq!(found("arial").unwrap(), 1);
    assert_eq!(found("ARIAL BOLD").unwrap(), 1);
    assert_eq!(found("Times-Italic").unwrap(), 1);
    assert!(matches!(found("Times Bold"), Err(SelectionError::NotFound)));
    assert!(matches!(found("Times Nova"), Err(SelectionError::NotFound)));
}

/// The fonts found for the names an added font has are forgotten, by its
/// family or its full name, to be found again; those of other names are
/// kept.
#[test]
fn the_fonts_found_for_an_added_fonts_names_are_forgotten() {
    let Some(bytes) = bytes(ARIAL_BOLD) else {
        return;
    };
    let system = MacTextSystem::new();
    {
        let mut state = system.0.write();
        for name in ["arial", "Arial Bold", "Helvetica"] {
            state.font_selections.insert(font(name), FontId(9));
            let key = super::super::FontKey {
                font_family: name.into(),
                font_features: Default::default(),
                font_fallbacks: None,
            };
            state.font_ids_by_font_key.insert(key, Default::default());
        }
    }
    system.add_fonts(vec![Cow::Owned(bytes)]).unwrap();
    let state = system.0.read();
    let selected: Vec<_> = state
        .font_selections
        .keys()
        .map(|font| font.family.to_string())
        .collect();
    assert_eq!(selected, ["Helvetica"]);
    let keyed: Vec<_> = state
        .font_ids_by_font_key
        .keys()
        .map(|key| key.font_family.to_string())
        .collect();
    assert_eq!(keyed, ["Helvetica"]);
}

/// A font's families and full names are read from its Microsoft name
/// records, each once, in each language they're in, its PostScript name
/// after the full names.
#[test]
fn a_fonts_names_are_read_from_its_microsoft_name_records() {
    let Some(bytes) = bytes(ARIAL_BOLD) else {
        return;
    };
    let font = FontKitFont::from_bytes(Arc::new(bytes), 0).unwrap();
    let (families, full) = names(&font, "Arial-BoldMT".to_owned());
    assert_eq!(families.as_slice(), ["Arial"]);
    for name in [
        "Arial Bold",
        "Arial Fett",
        "Arial Negrita",
        "Arial Полужирный",
    ] {
        assert_eq!(
            full.iter().filter(|full| *full == name).count(),
            1,
            "{name}"
        );
    }
    assert_eq!(full.last().unwrap(), "Arial-BoldMT");
    assert_eq!(full.len(), 23, "{full:?}");
}

/// A font asked for by a full name of one added is found, where no family
/// of that name is installed, and bytes that aren't a font say so.
#[test]
fn a_font_is_found_by_the_full_name_of_one_added_and_bytes_not_a_font_say_so() {
    let Some((system, _)) = added(ARIAL_BOLD) else {
        return;
    };
    let font_id = system.font_id(&font("arial fett")).unwrap();
    let postscript = system.0.read().postscript_names_by_font_id[&font_id].clone();
    assert_eq!(postscript, "Arial-BoldMT");
    let not_a_font = vec![Cow::Owned(b"not a font".to_vec())];
    assert!(system.add_fonts(not_a_font).is_err());
}
