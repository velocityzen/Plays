use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;

use super::*;
use media::testing::{fixture, made::media};
use test_hooks::testing::test_folder;

/// A copy of the file `from` with the name `name`, in the new folder `folder`.
fn copied(from: &Path, folder: &str, name: &str) -> PathBuf {
    let folder = test_folder(folder);
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    // Without the attributes that the original can have.
    fs::write(&path, fs::read(from).unwrap()).unwrap();
    path
}

/// The value of `name` in the file at `path`, as Spotlight reads it.
fn value(path: &Path, name: &str) -> Option<Plist> {
    let bytes = File::at(path).unwrap().value(name).ok()?;
    assert!(bytes.starts_with(b"bplist00"), "{name}");
    Some(plist::from_bytes(&bytes).unwrap())
}

fn text(path: &Path, name: &str) -> Option<String> {
    value(path, name)?.into_string()
}

#[test]
fn a_video_gets_its_details_and_keeps_its_content_and_date() {
    let path = copied(&fixture("clip.mp4"), "details-mp4", "clip.mp4");
    let (content, date) = (
        fs::read(&path).unwrap(),
        fs::metadata(&path).unwrap().modified().unwrap(),
    );
    assert_eq!(store(&path).unwrap(), Stored::Changed);

    let probe = Probe::of_file_alone(&path).unwrap();
    let mut names = Vec::new();
    for (name, wanted) in attributes(&probe) {
        let found = value(&path, name);
        if !is_stored(name) {
            assert_eq!(found, None, "{name} is left to macOS");
            continue;
        }
        let found = found.unwrap_or_else(|| panic!("no {name}"));
        match wanted {
            Value::Text(text) => assert_eq!(found.as_string(), Some(&*text)),
            Value::Number(number) => assert_eq!(found.as_real(), Some(number)),
            Value::Texts(texts) => {
                let found = found.into_array().unwrap();
                let found: Vec<_> = found.iter().filter_map(Plist::as_string).collect();
                assert_eq!(found, texts);
            }
        }
        names.push(name);
    }
    for name in ["kMDItemCodecs", "com_2dubs_plays_video"] {
        assert!(names.contains(&name), "{name} in {names:?}");
    }
    assert_eq!(fs::read(&path).unwrap(), content);
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), date);
}

/// What Get Info says about the format of `film` once it has the name `name`.
fn format_in(film: &Path, name: &str) -> String {
    let path = copied(film, &format!("details-{name}"), name);
    assert!(can_store(&path), "{name}");
    assert_eq!(store(&path).unwrap(), Stored::Changed, "{name}");
    assert!(value(&path, CODECS).is_some(), "{name}");
    let format = text(&path, "com_2dubs_plays_container").unwrap();
    format.split(" · ").next().unwrap().to_owned()
}

#[test]
fn a_quicktime_movie_gets_its_details_too() {
    let film = fixture("uncommon-order.mov");
    assert_eq!(format_in(&film, "Film.MOV"), "QuickTime / MOV");
}

#[test]
fn the_other_films_that_macos_reads_get_theirs() {
    let clip = fixture("clip.mp4");
    let made = |name: &str, how: &str| {
        let from = ["-i", clip.to_str().unwrap()];
        media(
            name,
            &[&from[..], &how.split(' ').collect::<Vec<_>>()].concat(),
        )
    };
    let film = made("details.m4v", "-c copy");
    assert_eq!(format_in(&film, "film.m4v"), "MP4");
    let film = made("details.3gp", "-c copy");
    assert_eq!(format_in(&film, "film.3gp"), "3GP");
    let film = made("details.mpg", "-r 25 -c:v mpeg2video -c:a mp2");
    for name in ["film.mpg", "film.mpeg"] {
        assert!(format_in(&film, name).starts_with("MPEG-PS"), "{name}");
    }
}

#[test]
fn details_that_are_there_are_not_written_again() {
    let path = copied(&fixture("clip.mp4"), "details-twice", "clip.mp4");
    assert_eq!(store(&path).unwrap(), Stored::Changed);
    assert_eq!(store(&path).unwrap(), Stored::Unchanged);
}

#[test]
fn details_that_are_no_longer_right_are_replaced_or_removed() {
    let path = copied(&fixture("clip.mp4"), "details-old", "clip.mp4");
    let file = File::at(&path).unwrap();
    let old = |text: &str| encoded(Value::Text(text.into())).unwrap();
    file.set("com_2dubs_plays_hdr", &old("HDR10")).unwrap();
    file.set("com_2dubs_plays_video", &old("AV1")).unwrap();
    file.set("com_2dubs_plays_audio", b"no property list")
        .unwrap();

    assert_eq!(store(&path).unwrap(), Stored::Changed);
    assert_eq!(text(&path, "com_2dubs_plays_hdr"), None, "it is SDR");
    let video = text(&path, "com_2dubs_plays_video").unwrap();
    assert!(video.starts_with("H.264"), "{video}");
    assert!(text(&path, "com_2dubs_plays_audio").is_some());
    assert_eq!(store(&path).unwrap(), Stored::Unchanged);
}

#[test]
fn the_attributes_of_others_stay() {
    let path = copied(&fixture("clip.mp4"), "details-others", "clip.mp4");
    let file = File::at(&path).unwrap();
    let comment = encoded(Value::Text("Seen twice".into())).unwrap();
    file.set("kMDItemFinderComment", &comment).unwrap();
    store(&path).unwrap();
    assert_eq!(file.value("kMDItemFinderComment").unwrap(), comment);
    assert!(
        file.names().unwrap().iter().all(|name| is_stored(name)),
        "it is none of those Plays replaces"
    );
}

#[test]
fn a_file_that_cannot_be_changed_is_an_error_and_stays() {
    let path = copied(&fixture("clip.mp4"), "details-locked", "clip.mp4");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
    let err = store(&path).unwrap_err();
    let err = err.downcast::<io::Error>().unwrap();
    assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(File::at(&path).unwrap().names().unwrap(), [""; 0]);
}

#[test]
fn what_is_no_video_or_missing_gets_nothing() {
    let path = copied(&fixture("clip.mp4"), "details-none", "notes.mp4");
    fs::write(&path, "Notes, and no film").unwrap();
    assert!(store(&path).is_err());
    assert_eq!(File::at(&path).unwrap().names().unwrap(), [""; 0]);
    assert!(store(&path.with_file_name("missing.mp4")).is_err());
    assert!(!path.with_file_name("missing.mp4").exists());
}

#[test]
fn only_what_macos_reads_itself_can_get_details() {
    for name in ["film.mp4", "FILM.MP4", "a.b.mov", "film.m4v", "film.3gp"] {
        assert!(can_store(Path::new(name)), "{name}");
    }
    for name in ["film.mkv", "film.avi", "song.m4a", "mp4", "film", ".mp4"] {
        assert!(!can_store(Path::new(name)), "{name}");
    }
}

#[test]
fn a_long_and_foreign_text_is_the_same_once_read() {
    let path = copied(&fixture("clip.mp4"), "details-long", "clip.mp4");
    let long = "1. 日本語 · TrueHD Atmos 7.1 – “Kommentar”\n".repeat(200);
    let file = File::at(&path).unwrap();
    file.set(
        "com_2dubs_plays_audio",
        &encoded(Value::Text(long.clone())).unwrap(),
    )
    .unwrap();
    assert_eq!(text(&path, "com_2dubs_plays_audio"), Some(long));
}

/// A film with chapters has a number too, which is no text.
#[test]
fn the_number_of_chapters_is_a_number() {
    let chapters = fixture("clip-chapters.mkv");
    let film = media(
        "details-chapters.mp4",
        &["-i", chapters.to_str().unwrap(), "-c", "copy", "-sn"],
    );
    let path = copied(&film, "details-chapters", "film.mp4");
    store(&path).unwrap();
    let count = value(&path, "com_2dubs_plays_chapters").unwrap();
    assert!(count.as_real().unwrap() >= 1.0, "{count:?}");
}
