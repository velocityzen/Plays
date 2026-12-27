use std::time::Duration;

use super::*;

fn playing(title: &str) -> NowPlaying {
    NowPlaying {
        title: title.into(),
        artist: Some("Artist".into()),
        album: Some("Album".into()),
        ..NowPlaying::default()
    }
}

#[test]
fn a_listing_holds_the_title_artist_and_album_in_utf_8() {
    let bytes = listing(&playing("Рэп"));
    let outer = items(&bytes);
    assert_eq!(outer.len(), 1);
    assert_eq!(outer[0].0, LISTING);
    let inner = items(outer[0].1);
    assert_eq!(
        inner,
        [
            (TITLE, "Рэп".as_bytes()),
            (ARTIST, &b"Artist"[..]),
            (ALBUM, &b"Album"[..]),
        ]
    );
    // Each length is the value's in bytes, not in characters.
    assert_eq!(&bytes[8..16], b"minm\0\0\0\x06");
}

#[test]
fn a_listing_leaves_out_what_is_not_known() {
    let now = NowPlaying {
        title: "Only a title".into(),
        ..NowPlaying::default()
    };
    let bytes = listing(&now);
    let inner = items(items(&bytes)[0].1);
    assert_eq!(inner, [(TITLE, &b"Only a title"[..])]);
}

#[test]
fn items_cut_short_are_left_out() {
    let bytes = listing(&playing("Title"));
    let whole = items(&bytes[8..]);
    assert_eq!(whole.len(), 3);
    // Short of the album's last byte, and of a length's.
    assert_eq!(items(&bytes[8..bytes.len() - 1]).len(), 2);
    assert_eq!(items(b"minm\0\0").len(), 0);
    // A length past the end.
    assert_eq!(items(b"minm\xff\xff\xff\xffabc").len(), 0);
    assert!(items(b"").is_empty());
}

#[test]
fn artwork_is_a_jpeg_or_a_png_and_nothing_else() {
    let jpeg = Artwork::of(Arc::from(&b"\xff\xd8\xff\xe0rest"[..])).unwrap();
    assert_eq!(jpeg.kind, "image/jpeg");
    let png = Artwork::of(Arc::from(&b"\x89PNG\r\n\x1a\nrest"[..])).unwrap();
    assert_eq!(png.kind, "image/png");
    for other in [&b"BMrest"[..], b"II*\0tiff", b"", b"\xff\xd8"] {
        assert_eq!(Artwork::of(Arc::from(other)), None, "{other:?}");
    }
}

#[test]
fn artwork_is_the_same_only_as_the_same_bytes() {
    let bytes: Arc<[u8]> = Arc::from(&b"\xff\xd8\xffcover"[..]);
    let cover = Artwork::of(bytes.clone()).unwrap();
    let with = |artwork| NowPlaying {
        artwork,
        ..playing("Title")
    };
    let before = with(Some(cover.clone()));
    assert!(!with(Artwork::of(bytes)).artwork_differs(Some(&before)));
    // The same picture read again is another.
    let again = Artwork::of(Arc::from(&b"\xff\xd8\xffcover"[..]));
    assert!(with(again).artwork_differs(Some(&before)));
    assert!(with(None).artwork_differs(Some(&before)));
    assert!(!with(None).artwork_differs(Some(&with(None))));
    assert!(with(Some(cover)).artwork_differs(None));
    assert!(!with(None).artwork_differs(None));
}

#[test]
fn a_listing_differs_by_its_title_artist_or_album_alone() {
    let before = playing("Title");
    let at = Instant::now();
    let progressed = NowPlaying {
        progress: Some(Progress {
            position: 1.0,
            at,
            speed: 1.0,
            duration: 10.0,
        }),
        ..playing("Title")
    };
    assert!(!progressed.listing_differs(Some(&before)));
    assert!(playing("Another").listing_differs(Some(&before)));
    let other_artist = NowPlaying {
        artist: None,
        ..playing("Title")
    };
    assert!(other_artist.listing_differs(Some(&before)));
    assert!(before.listing_differs(None));
}

fn progress(position: f64, at: Instant, speed: f64) -> Progress {
    Progress {
        position,
        at,
        speed,
        duration: 100.0,
    }
}

#[test]
fn progress_moves_on_at_its_speed_between_the_start_and_the_end() {
    let at = Instant::now();
    let later = |seconds| at + Duration::from_secs_f64(seconds);
    assert_eq!(progress(10.0, at, 1.0).position_at(later(5.0)), 15.0);
    assert_eq!(progress(10.0, at, 2.0).position_at(later(5.0)), 20.0);
    assert_eq!(progress(10.0, at, 0.0).position_at(later(5.0)), 10.0);
    assert_eq!(progress(10.0, later(5.0), 1.0).position_at(at), 5.0);
    assert_eq!(progress(98.0, at, 1.0).position_at(later(5.0)), 100.0);
    assert_eq!(progress(2.0, later(5.0), 1.0).position_at(at), 0.0);
}

#[test]
fn progress_told_again_as_it_goes_is_the_same() {
    let at = Instant::now();
    let first = progress(10.0, at, 1.0);
    let later = at + Duration::from_secs(3);
    assert!(progress(13.0, later, 1.0).goes_as(&first));
    assert!(progress(13.2, later, 1.0).goes_as(&first));
    // Sought, paused, or faster.
    assert!(!progress(40.0, later, 1.0).goes_as(&first));
    assert!(!progress(13.0, later, 0.0).goes_as(&first));
    assert!(!progress(13.0, later, 2.0).goes_as(&first));
    let longer = Progress {
        duration: 200.0,
        ..progress(13.0, later, 1.0)
    };
    assert!(!longer.goes_as(&first));
}

/// What plays on looks the same, and any other change does not.
#[test]
fn media_goes_as_before_until_something_else_changes() {
    let at = Instant::now();
    let later = at + Duration::from_secs(3);
    let png = |last: u8| Artwork::of(Arc::from([&b"\x89PNG\r\n\x1a\n"[..], &[last]].concat()));
    let first = NowPlaying {
        artwork: png(1),
        playing: true,
        progress: Some(progress(10.0, at, 1.0)),
        ..playing("Title")
    };
    let on = NowPlaying {
        progress: Some(progress(13.0, later, 1.0)),
        ..first.clone()
    };
    assert!(on.goes_as(&first));
    let changed = [
        NowPlaying {
            title: "Another".into(),
            ..on.clone()
        },
        NowPlaying {
            playing: false,
            ..on.clone()
        },
        NowPlaying {
            artwork: png(2),
            ..on.clone()
        },
        NowPlaying {
            artwork: None,
            ..on.clone()
        },
        NowPlaying {
            progress: Some(progress(40.0, later, 1.0)),
            ..on.clone()
        },
        NowPlaying {
            progress: None,
            ..on.clone()
        },
    ];
    for other in changed {
        assert!(!other.goes_as(&first), "{other:?}");
        assert!(!first.goes_as(&other), "{other:?}");
    }
    assert!(NowPlaying::default().goes_as(&NowPlaying::default()));
}

#[test]
fn progress_in_rtp_counts_back_to_the_start_and_on_to_the_end() {
    let at = Instant::now();
    let now = at + Duration::from_secs(2);
    // 12 s in, of 100, at 44.1 kHz.
    let (start, current, end) = progress(10.0, at, 1.0).in_rtp(1_000_000, now, 44_100);
    assert_eq!(current, 1_000_000);
    assert_eq!(start, 1_000_000 - 12 * 44_100);
    assert_eq!(end, start + 100 * 44_100);
    // RTP time wraps around.
    let (start, current, end) = progress(10.0, at, 1.0).in_rtp(100, now, 44_100);
    assert_eq!(current.wrapping_sub(start), 12 * 44_100);
    assert_eq!(end.wrapping_sub(start), 100 * 44_100);
    assert_eq!(
        progress_text((1, 2, 3)),
        "progress: 1/2/3\r\n",
        "as SET_PARAMETER takes it"
    );
}
