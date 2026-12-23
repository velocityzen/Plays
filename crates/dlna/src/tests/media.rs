use super::*;
use crate::xml::Element;

#[test]
fn protocol_info_entries_and_their_profiles() {
    let mp4 =
        Capability::parse("http-get:*:video/mp4:DLNA.ORG_PN=AVC_MP4_HP_HD_AAC;DLNA.ORG_FLAGS=8d70")
            .unwrap();
    assert_eq!(mp4.protocol, "http-get");
    assert_eq!(mp4.mime, "video/mp4");
    assert_eq!(mp4.profile.as_deref(), Some("AVC_MP4_HP_HD_AAC"));
    assert!(mp4.is_http() && mp4.takes("VIDEO/MP4") && !mp4.takes("video/mpeg"));
    assert_eq!(
        mp4.to_string(),
        "http-get:*:video/mp4:DLNA.ORG_PN=AVC_MP4_HP_HD_AAC;DLNA.ORG_FLAGS=8d70"
    );
    let any = Capability::parse("x-rincon:*:*:*").unwrap();
    assert!(any.takes("audio/flac") && !any.is_http());
    assert_eq!(any.profile, None);
    assert_eq!(Capability::parse("http-get:*:video/mp4"), None);
    assert_eq!(Capability::parse(""), None);
    let list = Capability::parse_list(
        " http-get:*:audio/mpeg:DLNA.ORG_PN=MP3, ,http-get:*:x/odd:a=1\\,2,broken",
    );
    assert_eq!(list.len(), 2);
    assert_eq!(list[1].info, "a=1,2");
}

#[test]
fn protocol_info_from_real_renderers() {
    let samsung = Capability::parse_list(include_str!("../../fixtures/samsung-protocol-info.txt"));
    assert_eq!(samsung.len(), 18);
    assert!(samsung.iter().all(Capability::is_http));
    assert!(
        samsung
            .iter()
            .any(|it| it.mime == "video/mpeg" && it.profile.as_deref() == Some("MPEG_TS_HD_NA"))
    );
    assert!(samsung.iter().any(|it| it.takes("text/srt")));
    let lg = Capability::parse_list(include_str!("../../fixtures/lg-protocol-info.txt"));
    assert_eq!(lg.len(), 11);
    assert_eq!(lg.iter().filter(|it| !it.is_http()).count(), 1);
    assert!(
        lg.iter()
            .any(|it| it.takes("video/x-matroska") && it.profile.is_none())
    );
    let devialet =
        Capability::parse_list(include_str!("../../fixtures/devialet-protocol-info.txt"));
    assert_eq!(devialet.len(), 57);
    assert!(
        devialet
            .iter()
            .all(|it| it.is_http() && it.profile.is_none())
    );
    assert!(
        devialet
            .iter()
            .any(|it| it.takes("audio/L16;rate=48000;channels=2"))
    );
    assert!(
        devialet
            .iter()
            .any(|it| it.mime == "audio/l16;channels=2;rate=44100")
    );
    assert!(!devialet.iter().any(|it| it.mime.starts_with("video/")));
    let sonos = Capability::parse_list(include_str!("../../fixtures/sonos-protocol-info.txt"));
    assert!(
        sonos
            .iter()
            .any(|it| it.is_http() && it.takes("audio/flac"))
    );
    assert!(
        !sonos
            .iter()
            .any(|it| it.is_http() && it.mime.starts_with("video/"))
    );
}

fn film() -> Media {
    Media {
        url: "http://192.0.2.1:8080/cast/media?x=1&y=2".into(),
        mime: "video/mpeg".into(),
        features: Some("DLNA.ORG_OP=10;DLNA.ORG_CI=1".into()),
        kind: Kind::Video,
        title: Some("Tom & Jerry".into()),
        artist: None,
        album: None,
        album_artist: None,
        cover: None,
        duration: Some(5400.25),
        size: None,
        subtitles: Some(Subtitles {
            url: "http://192.0.2.1:8080/cast/subs.srt".into(),
            mime: "text/srt".into(),
        }),
    }
}

#[test]
fn didl_lite_with_subtitles_both_ways() {
    let didl = Element::parse(&film().didl()).unwrap();
    let item = didl.child("item").unwrap();
    assert_eq!(item.child_text("title"), Some("Tom & Jerry"));
    assert_eq!(item.child_text("class"), Some("object.item.videoItem"));
    let res: Vec<&Element> = item.children("res").collect();
    assert_eq!(res.len(), 2);
    assert_eq!(res[0].text(), "http://192.0.2.1:8080/cast/media?x=1&y=2");
    assert_eq!(
        res[0].attribute("protocolInfo"),
        Some("http-get:*:video/mpeg:DLNA.ORG_OP=10;DLNA.ORG_CI=1")
    );
    assert_eq!(res[0].attribute("duration"), Some("1:30:00.250"));
    assert_eq!(res[0].attribute("size"), None);
    assert_eq!(res[1].text(), "http://192.0.2.1:8080/cast/subs.srt");
    assert_eq!(
        res[1].attribute("protocolInfo"),
        Some("http-get:*:text/srt:*")
    );
    let caption = item.child("CaptionInfoEx").unwrap();
    assert_eq!(caption.text(), "http://192.0.2.1:8080/cast/subs.srt");
    assert_eq!(caption.attribute("type"), Some("srt"));
    assert!(item.child("CaptionInfo").is_some());
}

#[test]
fn didl_lite_without_subtitles_or_title() {
    let song = Media {
        url: "http://192.0.2.1:8080/music/song.flac?token=1".into(),
        mime: "audio/flac".into(),
        features: None,
        kind: Kind::Audio,
        title: None,
        artist: None,
        album: None,
        album_artist: None,
        cover: None,
        duration: None,
        size: Some(123),
        subtitles: None,
    };
    let didl = Element::parse(&song.didl()).unwrap();
    let item = didl.child("item").unwrap();
    assert_eq!(item.child_text("title"), Some("song.flac"));
    assert_eq!(item.children("res").count(), 1);
    assert!(item.child("CaptionInfoEx").is_none());
    let res = item.child("res").unwrap();
    assert_eq!(
        res.attribute("protocolInfo"),
        Some("http-get:*:audio/flac:*")
    );
    assert_eq!(res.attribute("size"), Some("123"));
    assert_eq!(res.attribute("duration"), None);
    for tag in ["artist", "album", "albumArtist", "albumArtURI"] {
        assert!(item.child(tag).is_none(), "{tag}");
    }
}

#[test]
fn didl_lite_says_where_the_cover_is_and_of_which_profile() {
    let url = "http://192.0.2.1:8080/cast/beside1.jpg?a=1&b=2";
    let said = |png, size| {
        let song = Media {
            cover: Some(Picture {
                url: url.into(),
                png,
                size,
            }),
            ..film()
        };
        let didl = Element::parse(&song.didl()).unwrap();
        let cover = didl.child("item").unwrap().child("albumArtURI").unwrap();
        assert_eq!(cover.text(), url);
        cover.attribute("profileID").map(str::to_owned)
    };
    for (png, width, height, profile) in [
        (false, 160, 160, Some("JPEG_TN")),
        (false, 161, 160, Some("JPEG_SM")),
        (false, 160, 161, Some("JPEG_SM")),
        (false, 640, 480, Some("JPEG_SM")),
        (false, 600, 600, Some("JPEG_MED")),
        (false, 1024, 768, Some("JPEG_MED")),
        (false, 1000, 1000, Some("JPEG_LRG")),
        (false, 4096, 4096, Some("JPEG_LRG")),
        (false, 4097, 10, None),
        (true, 160, 160, Some("PNG_TN")),
        (true, 600, 600, Some("PNG_LRG")),
        (true, 10, 4097, None),
    ] {
        assert_eq!(
            said(png, Some((width, height))).as_deref(),
            profile,
            "{width} x {height}, a PNG: {png}"
        );
    }
    assert_eq!(said(false, None), None, "of a size not known");
}

#[test]
fn didl_lite_of_a_song_says_whose_it_is() {
    let song = Media {
        kind: Kind::Audio,
        title: Some("One <Two>".into()),
        artist: Some("Simon & Garfunkel".into()),
        album: Some("\"Best\" of".into()),
        album_artist: Some("Various Artists".into()),
        subtitles: None,
        ..film()
    };
    let didl = Element::parse(&song.didl()).unwrap();
    let item = didl.child("item").unwrap();
    let said = |tag| item.child_text(tag);
    assert_eq!(said("class"), Some("object.item.audioItem.musicTrack"));
    assert_eq!(said("title"), Some("One <Two>"));
    assert_eq!(said("artist"), Some("Simon & Garfunkel"));
    assert_eq!(said("album"), Some("\"Best\" of"));
    assert_eq!(said("albumArtist"), Some("Various Artists"));
    assert_eq!(item.child("res").unwrap().text(), song.url);
}

#[test]
fn times_as_renderers_say_them() {
    assert_eq!(clock(3723.9), "1:02:03");
    assert_eq!(clock(-5.0), "0:00:00");
    assert_eq!(clock_exact(59.9996), "0:01:00.000");
    assert_eq!(clock_exact(61.5), "0:01:01.500");
    assert_eq!(seconds("1:02:03"), Some(3723.0));
    assert_eq!(seconds("00:00:01.500"), Some(1.5));
    assert_eq!(seconds("+10:00:00"), Some(36000.0));
    assert_eq!(seconds("NOT_IMPLEMENTED"), None);
    assert_eq!(seconds(""), None);
    assert_eq!(seconds("1:2:3:4"), None);
}

/// A seek goes to the whole second its target says, as it's heard after.
#[test]
fn a_seek_goes_to_its_whole_second() {
    for (to, there) in [(1.0032, 1.0), (3723.9, 3723.0), (20.0, 20.0), (-5.0, 0.0)] {
        assert_eq!(sought(to), there, "{to}");
        assert_eq!(seconds(&clock(to)), Some(there), "{to} as Seek says it");
    }
    assert_eq!(sought(f64::NAN), 0.0);
}

#[test]
fn transport_states() {
    assert_eq!(
        TransportState::parse("PAUSED_PLAYBACK"),
        TransportState::Paused
    );
    assert_eq!(TransportState::parse(" PLAYING "), TransportState::Playing);
    assert_eq!(
        TransportState::parse("NO_MEDIA_PRESENT"),
        TransportState::NoMedia
    );
    assert_eq!(
        TransportState::parse("RECORDING"),
        TransportState::Other("RECORDING".into())
    );
}

#[test]
fn where_it_is_counts_once_heard_since_it_began_doing_what_it_does() {
    let start = std::time::Instant::now();
    let then = |ms| start + std::time::Duration::from_millis(ms);
    let mut status = Status::default();
    assert!(status.doing(TransportState::Stopped, then(0)));
    assert!(!status.placed_since_state(), "yet to be asked where");
    status.heard_at(None, then(0));
    assert!(status.placed_since_state(), "where it doesn't say");
    status.heard_at(Some(10.0), then(1));
    assert!(status.doing(TransportState::Playing, then(2)));
    assert!(!status.doing(TransportState::Playing, then(3)), "no news");
    assert_eq!(status.state_at, Some(then(2)));
    assert!(!status.placed_since_state(), "heard there before it played");
    status.heard_at(Some(10.0), then(4));
    assert!(status.placed_since_state(), "heard there since");
    status.heard_at(Some(10.0), then(5));
    assert_eq!(status.position_at, Some(then(4)), "first heard there");
}

/// What it plays, it plays since it was first heard to; and how long that
/// is isn't known by how long what it played before was.
#[test]
fn what_it_plays_counts_from_when_it_was_first_heard() {
    let start = std::time::Instant::now();
    let then = |ms| start + std::time::Duration::from_millis(ms);
    let mut status = Status::default();
    status.playing("http://192.0.2.1/a", then(0));
    status.duration = Some(60.0);
    status.playing("http://192.0.2.1/a", then(1));
    assert_eq!(status.url_at, Some(then(0)));
    assert_eq!(status.duration, Some(60.0));
    status.playing("http://192.0.2.1/b", then(2));
    assert_eq!(status.url.as_deref(), Some("http://192.0.2.1/b"));
    assert_eq!(status.url_at, Some(then(2)));
    assert_eq!(status.duration, None);
}

/// What a renderer reads of what a sender says of it: a song with its
/// cover, and a film with its subtitles, as Samsung TVs are told of them
/// too.
#[test]
fn what_didl_lite_says_is_read() {
    let song = Media {
        kind: Kind::Audio,
        mime: "audio/flac".into(),
        title: Some("A <Song> & more".into()),
        artist: Some("Someone".into()),
        album: Some("Album".into()),
        album_artist: Some("Many".into()),
        cover: Some(Picture {
            url: "http://192.0.2.1/cover.jpg?a=1&b=2".into(),
            png: false,
            size: Some((600, 600)),
        }),
        subtitles: None,
        duration: Some(185.25),
        ..film()
    };
    let read = Described::read(&song.didl());
    let expected = Described {
        title: song.title.clone(),
        artist: song.artist.clone(),
        album: song.album.clone(),
        album_artist: song.album_artist.clone(),
        cover: Some("http://192.0.2.1/cover.jpg?a=1&b=2".into()),
        mime: Some("audio/flac".into()),
        duration: Some(185.25),
        subtitles: None,
    };
    assert_eq!(read, expected);
    let subtitles = Subtitles {
        url: "http://192.0.2.1/film.srt".into(),
        mime: "text/srt".into(),
    };
    let film = Media {
        subtitles: Some(subtitles.clone()),
        ..film()
    };
    let read = Described::read(&film.didl());
    assert_eq!(read.subtitles, Some(subtitles.url));
    assert_eq!(read.mime, Some(film.mime));
    assert_eq!((read.artist, read.cover), (None, None));
    // As a sender that knows Samsung's way alone says it.
    let samsung = "<DIDL-Lite xmlns:sec=\"http://www.sec.co.kr/\"><item><res>http://a/v</res>\
         <sec:CaptionInfo sec:type=\"srt\">http://a/s.srt</sec:CaptionInfo></item></DIDL-Lite>";
    let read = Described::read(samsung);
    assert_eq!(read.subtitles.as_deref(), Some("http://a/s.srt"));
    assert_eq!((read.title, read.mime, read.duration), (None, None, None));
    // Another resource that's no text is no subtitles.
    let picture = "<DIDL-Lite><item><res protocolInfo=\"http-get:*:video/mp4:*\">http://a/v</res>\
         <res protocolInfo=\"http-get:*:image/jpeg:*\">http://a/i.jpg</res></item></DIDL-Lite>";
    let read = Described::read(picture);
    assert_eq!(read.mime.as_deref(), Some("video/mp4"));
    assert_eq!(read.subtitles, None);
}

/// With no metadata, or none it can read, it's of nothing known.
#[test]
fn metadata_that_says_nothing_is_read_as_nothing() {
    for nothing in [
        "",
        "NOT_IMPLEMENTED",
        "<DIDL-Lite/>",
        "<DIDL-Lite><item/></DIDL-Lite>",
        "<DIDL-Lite><item><title> </title></item></DIDL-Lite>",
        "<DIDL-Lite><item><title>cut off",
    ] {
        assert_eq!(Described::read(nothing), Described::default(), "{nothing}");
    }
}
