use super::*;
use crate::cast::target::Cover;

fn video(profile: &Profile) -> Vec<VideoCodec> {
    profile.video.clone()
}

#[test]
fn the_first_chromecasts_get_h264_up_to_1080p_and_their_files() {
    let first = profile("Chromecast", true);
    assert_eq!(video(&first), [VideoCodec::H264, VideoCodec::Vp8]);
    assert_eq!(first.audio, SOUND);
    assert_eq!(first.files, FILES);
    assert_eq!(first.max_size, Some(FULL_HD));
    assert_eq!(first.max_bit_depth, 8);
    assert!(first.hdr.is_empty());
    assert_eq!(first.hls, Some(Segments::Ts));
    assert!(first.fetches_urls);
    assert!(!first.hls_subtitles, "they go beside it");
    assert!(!first.stream);
}

#[test]
fn an_ultra_and_a_google_tv_get_hevc_vp9_and_hdr() {
    let ultra = profile("Chromecast Ultra", true);
    assert_eq!(
        video(&ultra),
        [
            VideoCodec::H264,
            VideoCodec::Hevc,
            VideoCodec::Vp9,
            VideoCodec::Vp8
        ]
    );
    assert_eq!(ultra.max_size, Some(UHD));
    assert_eq!(ultra.max_bit_depth, 10);
    assert_eq!(ultra.hdr, [Hdr::Hdr10]);
    assert_eq!(ultra.hls, Some(Segments::Fmp4));

    let google_tv = profile("Chromecast with Google TV", true);
    assert_eq!(video(&google_tv), video(&ultra));
    assert_eq!(google_tv.max_size, Some(UHD));
    assert_eq!(google_tv.hdr, [Hdr::Hdr10, Hdr::Hlg]);

    let hd = profile("Chromecast HD", true);
    assert_eq!(video(&hd), video(&ultra));
    assert_eq!(hd.max_size, Some(FULL_HD), "the HD one");
    assert_eq!(hd.hdr, [Hdr::Hdr10, Hdr::Hlg]);
    assert_eq!(hd.max_bit_depth, 10);
}

#[test]
fn a_google_tv_streamer_gets_av1_too() {
    let streamer = profile("Google TV Streamer", true);
    assert!(streamer.video.contains(&VideoCodec::Av1));
    assert!(streamer.video.contains(&VideoCodec::Hevc));
    assert_eq!(streamer.max_size, Some(UHD));
    assert_eq!(streamer.hls, Some(Segments::Fmp4));
}

#[test]
fn any_other_tv_gets_h264_and_aac() {
    let other = profile("BRAVIA 4K VH2", true);
    assert_eq!(video(&other), [VideoCodec::H264]);
    assert_eq!(other.audio, [AudioCodec::Aac]);
    assert_eq!(other.files, [Container::Mp4]);
    assert_eq!(other.max_size, Some(FULL_HD));
    assert_eq!(other.hls, Some(Segments::Ts));
    assert!(!other.hls_subtitles);
}

#[test]
fn a_speaker_gets_sound_as_files_or_hls() {
    for model in ["Google Nest Mini", "Google Cast Group", "Chromecast"] {
        let speaker = profile(model, false);
        assert_eq!(speaker.files, FILES, "{model}");
        assert_eq!(speaker.audio, SOUND, "{model}");
        assert_eq!(speaker.hls, Some(Segments::Ts), "{model}");
        assert_eq!(speaker.max_channels, 2, "{model}");
    }
}

#[test]
fn subtitles_look_as_settings_say() {
    let settings = SubtitleStyle {
        font: "Avenir".into(),
        weight: SubtitleWeight::Bold,
        size: 1.5,
        color: Rgb(0xffcc00),
        edge: SubtitleEdge::Shadow,
        edge_color: Rgb(0x102030),
        background: Rgb(0x000000),
        background_opacity: 0.5,
        ..SubtitleStyle::default()
    };
    assert_eq!(
        style(&settings),
        TextTrackStyle {
            foreground: Color([0xff, 0xcc, 0x00, 0xff]),
            background: Color([0, 0, 0, 0x80]),
            edge: Edge::DropShadow,
            edge_color: Color([0x10, 0x20, 0x30, 0xff]),
            font_scale: 1.5,
            font_family: Some("Avenir".into()),
            generic_family: FontFamily::SansSerif,
            bold: true,
            italic: false,
        }
    );
    let plain = style(&SubtitleStyle {
        font: String::new(),
        weight: SubtitleWeight::Medium,
        edge: SubtitleEdge::Outline,
        background_opacity: 0.0,
        ..SubtitleStyle::default()
    });
    assert_eq!(plain.font_family, None, "the device's own");
    assert!(!plain.bold);
    assert_eq!(plain.edge, Edge::Outline);
    assert_eq!(plain.background.0[3], 0, "no box");
    let none = style(&SubtitleStyle {
        edge: SubtitleEdge::None,
        ..SubtitleStyle::default()
    });
    assert_eq!(none.edge, Edge::None);
}

/// The receiver shows the cover with the title, a video's as a song's, and
/// is told of none where there is none.
#[test]
fn a_cover_is_loaded_with_what_it_is_the_cover_of() {
    let load = |sound: bool, cover: Option<Cover>| Load {
        url: "http://192.0.2.1:1/t/media".into(),
        mime: if sound { "audio/flac" } else { "video/mp4" }.into(),
        protocol_info: String::new(),
        tags: Tags::titled("America"),
        cover,
        sound,
        duration: Some(60.0),
        live: false,
        segments: None,
        file: true,
        start: 0.0,
        autoplay: true,
        volume: 1.0,
        muted: false,
        subtitles: None,
        picture_here: false,
        starts_at_url: false,
        played: None,
        cast_id: String::new(),
    };
    let cover = Cover {
        url: "http://192.0.2.1:1/t/beside1.jpg".into(),
        png: false,
        size: Some((600, 375)),
    };
    for sound in [true, false] {
        let media = media_of(&load(sound, Some(cover.clone())));
        assert_eq!(media.title.as_deref(), Some("America"));
        assert_eq!(
            media.cover,
            Some(Image {
                url: cover.url.clone(),
                size: Some((600, 375)),
            })
        );
        assert_eq!(media_of(&load(sound, None)).cover, None);
    }
}

/// A song says whose it is, by its album's artist where it has none of its
/// own. A video, a film's sound or a radio is no song.
#[test]
fn only_sound_with_an_artist_or_an_album_is_a_song() {
    let named = |text: &str| Some(text.to_owned());
    let tags = Tags {
        title: named("America"),
        artist: named("Simon & Garfunkel"),
        album: named("Bookends"),
        album_artist: named("Various Artists"),
    };
    assert_eq!(
        song(true, &tags),
        Some(Song {
            artist: named("Simon & Garfunkel"),
            album: named("Bookends"),
            album_artist: named("Various Artists"),
        })
    );
    let by_many = Tags {
        artist: None,
        album: None,
        ..tags.clone()
    };
    assert_eq!(
        song(true, &by_many),
        Some(Song {
            artist: named("Various Artists"),
            album: None,
            album_artist: named("Various Artists"),
        })
    );
    assert_eq!(song(false, &tags), None);
    assert_eq!(song(true, &Tags::titled("News at Ten")), None);
}

/// Without a test's hooks, Chromecast casting finds no device but those it
/// looks for.
#[test]
fn without_a_tests_hooks_chromecast_finds_no_more() {
    use crate::hooks::Unhooked;

    assert_eq!(size_of::<Unhooked>(), 0);
    assert!(Unhooked.found().is_empty());
}
