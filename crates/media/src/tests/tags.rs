use std::path::PathBuf;

use super::*;
use crate::testing::made::media;
use crate::testing::{fixture, ignored};

fn song() -> Tags {
    Tags {
        title: Some("America".into()),
        artist: Some("Simon & Garfunkel".into()),
        album: Some("Bookends".into()),
        album_artist: Some("Various Artists".into()),
        track: Some(3),
        disc: Some(1),
        year: Some(1968),
    }
}

/// Half a second of a tone as FFmpeg's `codec`, with `tags`, in a file
/// called `name`.
fn tone(name: &str, codec: &str, tags: &[&str]) -> PathBuf {
    let mut args = vec!["-f", "lavfi", "-i"];
    args.extend(["sine=frequency=440:sample_rate=48000:duration=0.5"]);
    args.extend(["-c:a", codec]);
    args.extend(tags.iter().flat_map(|tag| ["-metadata", tag]));
    media(name, &args)
}

const SONG: [&str; 7] = [
    "title=America",
    "artist=Simon & Garfunkel",
    "album=Bookends",
    "album_artist=Various Artists",
    "track=3/12",
    "disc=1/2",
    "date=1968-04-03",
];

/// Ogg keeps them on its sound, and each of the others in its own way.
#[test]
fn a_song_says_the_same_in_every_format() {
    for (name, codec) in [
        ("tags/song.flac", "flac"),
        ("tags/song.m4a", "aac"),
        ("tags/song.mp3", "libmp3lame"),
        ("tags/song.mka", "flac"),
        ("tags/song.opus", "libopus"),
    ] {
        let read = Tags::read(&tone(name, codec, &SONG)).unwrap();
        assert_eq!(read, song(), "{name}");
    }
}

/// As Linux may have one: macOS's own disks refuse a name that isn't
/// UTF-8.
#[cfg(target_os = "linux")]
#[test]
fn a_song_whose_name_isnt_utf8_says_the_same() {
    use std::os::unix::ffi::OsStrExt as _;
    let folder = crate::testing::test_folder("tags-odd-name");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(std::ffi::OsStr::from_bytes(b"song\xff.flac"));
    std::fs::copy(tone("tags/song.flac", "flac", &SONG), &path).unwrap();
    assert_eq!(Tags::read(&path).unwrap(), song());
}

#[test]
fn a_song_from_a_shop_says_its_place_on_the_album() {
    let Some(path) = ignored("01 Рэп больше не кал.m4a") else {
        return;
    };
    let read = Tags::read(&path).unwrap();
    assert_eq!(read.title.as_deref(), Some("Рэп больше не кал"));
    assert_eq!(read.artist.as_deref(), Some("2h Company"));
    assert_eq!(read.album.as_deref(), Some("Искусство ухода за АК-47"));
    assert_eq!((read.track, read.disc, read.year), (Some(1), None, None));
}

#[test]
fn a_file_with_no_tags_says_nothing() {
    for name in ["tone.m4a", "clip.mp4"] {
        assert_eq!(Tags::read(&fixture(name)).unwrap(), Tags::default());
    }
}

/// A film's sound may be titled for what it is, such as "Stereo", and be
/// numbered as a stream is.
#[test]
fn a_film_says_nothing_its_sound_does() {
    let path = media(
        "tags/film-numbered.mkv",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=160x120:rate=25:duration=0.4",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=0.4",
            "-c:v",
            "libx264",
            "-c:a",
            "libopus",
            "-metadata",
            "title=Playtime",
            "-metadata",
            "DATE_RELEASED=1967",
            "-metadata:s:a:0",
            "title=Stereo",
            "-metadata:s:a:0",
            "artist=Sound Crew",
        ],
    );
    let film = Tags {
        year: Some(1967),
        ..Tags::titled("Playtime")
    };
    assert_eq!(Tags::read(&path).unwrap(), film);
}

#[test]
fn what_isnt_a_file_cant_be_read() {
    let folder = crate::testing::test_folder("tags-unreadable");
    std::fs::create_dir_all(&folder).unwrap();
    let odd = PathBuf::from("song\0.flac");
    for path in [odd, folder.join("gone.flac"), folder] {
        let why = Tags::read(&path).unwrap_err().to_string();
        assert!(why.contains(&path.display().to_string()), "{why}");
    }
}

#[test]
fn a_place_is_what_comes_before_how_many_there_are() {
    for (tag, says) in [
        ("3", Some(3)),
        ("03", Some(3)),
        ("3/12", Some(3)),
        (" 3 / 12", Some(3)),
        ("0", None),
        ("0/12", None),
        ("/12", None),
        ("", None),
        ("A3", None),
        ("-3", None),
        ("99999999999", None),
    ] {
        assert_eq!(place(tag), says, "{tag:?}");
    }
}

#[test]
fn a_date_starts_with_its_year() {
    for (tag, says) in [
        ("1968", Some(1968)),
        ("1968-04-03", Some(1968)),
        ("2010-05-10T11:29:09.000000Z", Some(2010)),
        ("19680403", Some(1968)),
        ("0000", None),
        ("0000-00-00", None),
        ("68", None),
        ("196", None),
        ("04/03/1968", None),
        ("19684", None),
        ("April 1968", None),
        ("１９６８", None),
        ("", None),
    ] {
        assert_eq!(year(tag), says, "{tag:?}");
    }
}

#[test]
fn tags_are_filled_in_by_others_only_where_they_say_nothing() {
    let others = Tags {
        title: Some("Another".into()),
        artist: Some("Someone".into()),
        album: Some("Elsewhere".into()),
        album_artist: Some("Anyone".into()),
        track: Some(7),
        disc: Some(2),
        year: Some(2001),
    };
    assert_eq!(song().or(&others), song());
    assert_eq!(Tags::default().or(&others), others);
    let filled = Tags::titled("America").or(&others);
    assert_eq!(filled.title.as_deref(), Some("America"));
    assert_eq!(filled.artist.as_deref(), Some("Someone"));
    assert_eq!((filled.track, filled.year), (Some(7), Some(2001)));
}

#[test]
fn a_song_is_by_its_artist_or_else_its_albums() {
    let by = |artist: Option<&str>, album_artist: Option<&str>| {
        let tags = Tags {
            artist: artist.map(str::to_owned),
            album_artist: album_artist.map(str::to_owned),
            ..Tags::default()
        };
        tags.artist_or_album_artist().map(str::to_owned)
    };
    assert_eq!(by(Some("One"), Some("Many")).as_deref(), Some("One"));
    assert_eq!(by(None, Some("Many")).as_deref(), Some("Many"));
    assert_eq!(by(None, None), None);
}
