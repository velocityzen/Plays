use super::*;

fn song() -> MediaInfo {
    MediaInfo {
        title: Some("America".into()),
        artist: Some("Simon & Garfunkel".into()),
        album: Some("Bookends".into()),
        album_artist: Some("Various Artists".into()),
        ..MediaInfo::default()
    }
}

#[test]
fn a_file_says_what_its_tags_do_but_for_blank_ones() {
    let tags = Tags::of(&song());
    assert_eq!(tags.title.as_deref(), Some("America"));
    assert_eq!(tags.artist.as_deref(), Some("Simon & Garfunkel"));
    assert_eq!(tags.album.as_deref(), Some("Bookends"));
    assert_eq!(tags.album_artist.as_deref(), Some("Various Artists"));
    let blank = MediaInfo {
        title: Some(String::new()),
        artist: Some(" ".into()),
        album: Some("\t".into()),
        album_artist: Some("\n".into()),
        ..MediaInfo::default()
    };
    assert_eq!(Tags::of(&blank), Tags::default());
    assert_eq!(Tags::of(&MediaInfo::default()), Tags::default());
}

#[test]
fn tags_are_filled_in_by_others_only_where_they_say_nothing() {
    let others = Tags {
        title: Some("Another".into()),
        artist: Some("Someone".into()),
        album: Some("Elsewhere".into()),
        album_artist: Some("Anyone".into()),
    };
    let own = Tags::of(&song());
    assert_eq!(own.clone().or(&others), own);
    assert_eq!(Tags::default().or(&others), others);
    let filled = Tags::titled("America").or(&others);
    assert_eq!(filled.title.as_deref(), Some("America"));
    assert_eq!(filled.artist.as_deref(), Some("Someone"));
}

#[test]
fn a_song_is_by_its_artist_or_else_its_albums() {
    let by = |artist: Option<&str>, album_artist: Option<&str>| {
        let tags = Tags {
            artist: artist.map(str::to_owned),
            album_artist: album_artist.map(str::to_owned),
            ..Tags::default()
        };
        tags.by().map(str::to_owned)
    };
    assert_eq!(by(Some("One"), Some("Many")).as_deref(), Some("One"));
    assert_eq!(by(None, Some("Many")).as_deref(), Some("Many"));
    assert_eq!(by(None, None), None);
}
