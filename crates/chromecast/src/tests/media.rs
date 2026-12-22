use super::*;

#[test]
fn media_with_subtitles_as_load_takes_it() {
    let media = Media {
        url: "http://192.0.2.1:8080/a/master.m3u8".into(),
        content_type: "application/x-mpegURL".into(),
        stream_type: StreamType::Buffered,
        title: Some("A Film".into()),
        song: None,
        cover: None,
        duration: Some(5400.0),
        text_tracks: vec![TextTrack {
            id: 1,
            url: "http://192.0.2.1:8080/a/subs.vtt".into(),
            content_type: "text/vtt".into(),
            name: "English".into(),
            language: Some("en".into()),
        }],
        hls_segments: Some(HlsSegments::Fmp4),
    };
    let style = TextTrackStyle {
        font_scale: 1.25,
        italic: true,
        ..TextTrackStyle::default()
    };
    let json = media.json(Some(&style));
    assert_eq!(json["contentId"], media.url);
    assert_eq!(json["streamType"], "BUFFERED");
    assert_eq!(
        json["metadata"],
        json!({"metadataType": 0, "title": "A Film"})
    );
    assert_eq!(json["duration"], 5400.0);
    assert_eq!(json["hlsSegmentFormat"], "fmp4");
    assert_eq!(json["hlsVideoSegmentFormat"], "fmp4");
    assert_eq!(
        json["tracks"][0]["trackContentId"],
        "http://192.0.2.1:8080/a/subs.vtt"
    );
    assert_eq!(json["tracks"][0]["language"], "en");
    let style = &json["textTrackStyle"];
    assert_eq!(style["foregroundColor"], "#FFFFFFFF");
    assert_eq!(style["backgroundColor"], "#00000000");
    assert_eq!(style["edgeType"], "OUTLINE");
    assert_eq!(style["fontScale"], 1.25);
    assert_eq!(style["fontStyle"], "ITALIC");
    assert!(style.get("fontFamily").is_none());
}

#[test]
fn a_cover_is_shown_with_the_title_of_a_song_or_of_anything_else() {
    let shown = |song: Option<Song>, size| {
        let media = Media {
            url: "http://192.0.2.1:8080/a/song.flac".into(),
            content_type: "audio/flac".into(),
            stream_type: StreamType::Buffered,
            title: Some("America".into()),
            song,
            cover: Some(Image {
                url: "http://192.0.2.1:8080/a/beside1.jpg".into(),
                size,
            }),
            duration: None,
            text_tracks: Vec::new(),
            hls_segments: None,
        };
        media.json(None)["metadata"].clone()
    };
    let url = "http://192.0.2.1:8080/a/beside1.jpg";
    assert_eq!(
        shown(None, Some((600, 400))),
        json!({
            "metadataType": 0,
            "title": "America",
            "images": [{"url": url, "width": 600, "height": 400}],
        })
    );
    let song = shown(Some(Song::default()), None);
    assert_eq!(song["metadataType"], 3);
    assert_eq!(song["images"], json!([{"url": url}]), "of a size not known");
}

#[test]
fn a_song_is_shown_with_what_it_says_of_itself() {
    let shown = |title: Option<&str>, song: Song| {
        let media = Media {
            url: "http://192.0.2.1:8080/a/song.flac".into(),
            content_type: "audio/flac".into(),
            stream_type: StreamType::Buffered,
            title: title.map(str::to_owned),
            song: Some(song),
            cover: None,
            duration: None,
            text_tracks: Vec::new(),
            hls_segments: None,
        };
        media.json(None)["metadata"].clone()
    };
    let song = Song {
        artist: Some("Simon & Garfunkel".into()),
        album: Some("Bookends".into()),
        album_artist: Some("Various Artists".into()),
    };
    assert_eq!(
        shown(Some("America"), song),
        json!({
            "metadataType": 3,
            "title": "America",
            "artist": "Simon & Garfunkel",
            "albumName": "Bookends",
            "albumArtist": "Various Artists",
        })
    );
    // Only what it says.
    let song = Song {
        artist: Some("Simon & Garfunkel".into()),
        ..Song::default()
    };
    assert_eq!(
        shown(None, song),
        json!({"metadataType": 3, "artist": "Simon & Garfunkel"})
    );
}

#[test]
fn reads_what_the_device_says_it_is_doing() {
    let status = json!({
        "mediaSessionId": 3,
        "playerState": "PLAYING",
        "currentTime": 61.5,
        "activeTrackIds": [1],
        "currentItemId": 4,
        "media": {"contentId": "http://192.0.2.1/film.mp4", "duration": 5400.0},
    });
    assert_eq!(
        MediaStatus::read(&status),
        Some(MediaStatus {
            state: PlayerState::Playing,
            position: 61.5,
            duration: Some(5400.0),
            active_tracks: vec![1],
            media_session: 3,
            url: Some("http://192.0.2.1/film.mp4".into()),
            item: Some(4),
        })
    );
    // Named by either, or neither.
    let url = |media: Value| {
        let status = json!({"mediaSessionId": 3, "playerState": "PLAYING", "media": media});
        MediaStatus::read(&status).unwrap().url
    };
    let film = "http://192.0.2.1/film.mp4";
    assert_eq!(url(json!({"contentUrl": film})).as_deref(), Some(film));
    assert_eq!(url(json!({"duration": 5400.0})), None);
    let finished = json!({"mediaSessionId": 3, "playerState": "IDLE", "idleReason": "FINISHED"});
    assert_eq!(
        MediaStatus::read(&finished).unwrap().state,
        PlayerState::Idle(Some(IdleReason::Finished))
    );
    // Unless it's getting the next item.
    let mut between = finished.clone();
    between["loadingItemId"] = 5.into();
    let state = MediaStatus::read(&between).unwrap().state;
    assert_eq!(state, PlayerState::Buffering);
    between["idleReason"] = "ERROR".into();
    let state = MediaStatus::read(&between).unwrap().state;
    assert_eq!(state, PlayerState::Idle(Some(IdleReason::Error)));
    assert_eq!(MediaStatus::read(&json!({"playerState": "PLAYING"})), None);
}

/// Of the tracks a sender gives, those that aren't text, or don't say
/// where they are, are left out.
#[test]
fn only_text_tracks_that_say_where_they_are_are_read() {
    let track = |id: u32, kind: &str| json!({"trackId": id, "type": kind, "trackContentId": format!("http://192.0.2.1/{id}")});
    let media = json!({
        "contentId": "http://192.0.2.1/film.m3u8",
        "tracks": [track(1, "AUDIO"), track(2, "TEXT"), {"trackId": 3, "type": "TEXT"}],
    });
    let read = Media::read(&media).unwrap().text_tracks;
    let read: Vec<(u32, &str)> = read.iter().map(|it| (it.id, it.url.as_str())).collect();
    assert_eq!(read, [(2, "http://192.0.2.1/2")]);
}
