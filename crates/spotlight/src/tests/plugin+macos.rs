use std::fs;

use super::*;
use media::testing::{everything, made::media_folder};

/// The importer the factory makes, let go of at the end.
struct Made(*mut c_void);

impl Made {
    fn new() -> Self {
        let kind = CFUUID::from_uuid_bytes(None, id(IMPORTER_TYPE)).unwrap();
        // SAFETY: a valid id.
        let made = unsafe { PlaysImporterFactory(ptr::null(), &*kind) };
        assert!(!made.is_null());
        Self(made)
    }

    fn functions(&self) -> &'static Functions {
        // SAFETY: the factory made it, and it is not let go of yet.
        unsafe { &*self.0.cast::<Importer>() }.functions
    }

    /// What the importer says about the file at `path`, and whether it could
    /// read it.
    fn import(&self, path: &Path) -> (bool, CFRetained<Attributes>) {
        let into = Attributes::empty();
        let url = CFURL::from_file_path(path).unwrap();
        let kind = CFString::from_str("org.matroska.mkv");
        // SAFETY: all of them are valid.
        let read = unsafe { (self.functions().import)(self.0, &*into, &*kind, &*url) };
        (read != 0, into)
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        // SAFETY: as in `functions`; this is its last user.
        assert_eq!(unsafe { (self.functions().release)(self.0) }, 0);
    }
}

fn text(from: &Attributes, name: &str) -> Option<String> {
    let value = from.get(&CFString::from_str(name))?;
    Some(value.downcast_ref::<CFString>()?.to_string())
}

fn number(from: &Attributes, name: &str) -> Option<f64> {
    let value = from.get(&CFString::from_str(name))?;
    value.downcast_ref::<CFNumber>()?.as_f64()
}

#[test]
fn a_file_is_imported_into_the_dictionary() {
    let (read, found) = Made::new().import(&everything());
    assert!(read);
    assert_eq!(text(&found, "kMDItemTitle").as_deref(), Some("Probed"));
    assert_eq!(number(&found, "kMDItemPixelWidth"), Some(320.0));
    assert_eq!(number(&found, "com_2dubs_plays_chapters"), Some(2.0));
    assert_eq!(
        text(&found, "com_2dubs_plays_audio").as_deref(),
        Some("French · FLAC Stereo · 48 kHz · 16-bit · Commentary")
    );
    // The one inside, and not the file next to it.
    assert_eq!(
        text(&found, "com_2dubs_plays_subtitles").as_deref(),
        Some("SRT: English (Forced) (SDH)")
    );
    let codecs = found.get(&CFString::from_str("kMDItemCodecs")).unwrap();
    assert_eq!(codecs.downcast_ref::<CFArray>().unwrap().len(), 3);
}

#[test]
fn what_is_no_media_or_missing_changes_nothing() {
    let made = Made::new();
    let folder = media_folder();
    let notes = folder.join("spotlight-notes.mkv");
    fs::write(&notes, "Notes, and no film").unwrap();
    for path in [notes, folder.join("spotlight-missing.mkv")] {
        let (read, found) = made.import(&path);
        assert!(!read, "{path:?}");
        assert!(found.is_empty(), "{path:?}");
    }
    let functions = made.functions();
    // SAFETY: nothing is a value it takes.
    let read = unsafe { (functions.import)(made.0, ptr::null(), ptr::null(), ptr::null()) };
    assert_eq!(read, 0);
}

#[test]
fn the_factory_makes_importers_only() {
    // SAFETY: nothing, and a valid id.
    unsafe {
        assert!(PlaysImporterFactory(ptr::null(), ptr::null()).is_null());
        let other = CFUUID::from_uuid_bytes(None, id(URL_INTERFACE)).unwrap();
        assert!(PlaysImporterFactory(ptr::null(), &*other).is_null());
    }
}

#[test]
fn the_property_list_names_the_factory() {
    let plist = include_str!("../../resources/macos/Info.plist");
    let uuid = |bytes| {
        let uuid = CFUUID::from_uuid_bytes(None, id(bytes)).unwrap();
        CFUUID::new_string(None, Some(&uuid)).unwrap().to_string()
    };
    let factory = format!(
        "<key>{}</key>\n\t\t<string>PlaysImporterFactory</string>",
        uuid(FACTORY)
    );
    assert!(plist.contains(&factory), "{factory}");
    let of_importers = format!(
        "<key>{}</key>\n\t\t<array>\n\t\t\t<string>{}</string>",
        uuid(IMPORTER_TYPE),
        uuid(FACTORY)
    );
    assert!(plist.contains(&of_importers), "{of_importers}");
}

#[test]
fn an_importer_is_found_by_its_interfaces_and_counts_its_users() {
    let made = Made::new();
    let functions = made.functions();
    let ask = |interface| {
        let mut found = ptr::dangling_mut();
        // SAFETY: the importer has a user, and `found` is a place.
        let done = unsafe { (functions.query_interface)(made.0, id(interface), &mut found) };
        (done, found)
    };
    for interface in [URL_INTERFACE, UNKNOWN_INTERFACE] {
        assert_eq!(ask(interface), (S_OK, made.0));
        // SAFETY: the user that asking added.
        assert_eq!(unsafe { (functions.release)(made.0) }, 1);
    }
    assert_eq!(ask(IMPORTER_TYPE), (E_NOINTERFACE, ptr::null_mut()));
    // SAFETY: it has a user, and gets another one for a while.
    unsafe {
        assert_eq!((functions.add_ref)(made.0), 2);
        assert_eq!((functions.release)(made.0), 1);
    }
}
