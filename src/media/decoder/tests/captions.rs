use std::path::{Path, PathBuf};
use std::time::Duration;

use ffmpeg::{Packet, codec, media};
use ffmpeg_next as ffmpeg;

use super::super::StreamInfo;
use super::VideoCaptions;
use crate::media::player::Player;
use crate::media::source::Source;
use crate::media::subtitles::SubtitleDecoder;
use crate::media::tests::made::{kept, made_in};
use crate::media::tests::{options, subtitles_at, wait_until};
use crate::media::tracks::{Track, TrackKind};
use crate::ui::testing::fixture;

/// The pair a picture carries, by when it shows: a pop-on caption of
/// "HI", its loading resumed, its letters, then its end, which shows it,
/// at the 14th picture (0.52 s), decoded before the two showing before
/// it; erased at the 26th (1 s); one of "OK", shown at the last (1.96 s);
/// else nothing.
fn pair(shown: usize) -> [u8; 3] {
    match shown {
        11 | 30 => [0xFC, 0x94, 0x20],
        12 => [0xFC, 0xC8, 0x49],
        13 | 49 => [0xFC, 0x94, 0x2F],
        25 => [0xFC, 0x94, 0x2C],
        32 => [0xFC, 0x4F, 0xCB],
        _ => [0xFC, 0x80, 0x80],
    }
}

/// An SEI NAL unit of A/53's captions, holding `pair`.
fn sei(pair: [u8; 3]) -> Vec<u8> {
    let start = [0xB5, 0x00, 0x31, b'G', b'A', b'9', b'4', 3, 0x41, 0xFF];
    let payload = [&start[..], &pair, &[0xFF]].concat();
    let size = u8::try_from(payload.len()).unwrap();
    [&[0x06, 4, size][..], &payload, &[0x80]].concat()
}

/// `from`'s picture, each with an SEI of its pair before its slices, into
/// `to`. Its B-frames are decoded out of the order they show in, so its
/// pairs are too.
fn with_captions(from: &Path, to: &Path) -> Result<(), ffmpeg::Error> {
    let mut input = ffmpeg_safe::input_file(from)?;
    let (index, parameters, time_base) = {
        let stream = input.streams().best(media::Type::Video).unwrap();
        (stream.index(), stream.parameters(), stream.time_base())
    };
    let packets: Vec<Packet> = input
        .packets()
        .filter(|(stream, _)| stream.index() == index)
        .map(|(_, packet)| packet)
        .collect();
    let mut shows: Vec<i64> = packets.iter().filter_map(Packet::pts).collect();
    shows.sort_unstable();
    let mut output = ffmpeg::format::output(to)?;
    {
        let mut stream = output.add_stream(ffmpeg::encoder::find(codec::Id::None))?;
        stream.set_parameters(parameters);
        stream.set_time_base(time_base);
        // SAFETY: the stream's parameters are valid.
        unsafe { (*(*stream.as_mut_ptr()).codecpar).codec_tag = 0 };
    }
    output.write_header()?;
    let to_base = output.stream(0).unwrap().time_base();
    for packet in &packets {
        let shown = shows.binary_search(&packet.pts().unwrap()).unwrap();
        let unit = sei(pair(shown));
        let length = u32::try_from(unit.len()).unwrap().to_be_bytes();
        let mut with = Packet::copy(&[&length[..], &unit, packet.data().unwrap()].concat());
        with.set_pts(packet.pts());
        with.set_dts(packet.dts());
        with.set_duration(packet.duration());
        with.set_flags(packet.flags());
        with.set_stream(0);
        with.rescale_ts(time_base, to_base);
        with.set_position(-1);
        with.write_interleaved(&mut output)?;
    }
    output.write_trailer()
}

/// clip.mp4's picture with A/53's captions in its SEI: "HI" from 0.52 s
/// till 1 s, "OK" from 1.96 s. `script/make-fixtures` keeps it as
/// `clip-eia608.mp4`.
pub(crate) fn captioned() -> PathBuf {
    made_in(
        &kept(),
        "captions.mp4",
        "clip.mp4's picture with A/53 captions: HI from its 14th picture to its 26th, OK from its 50th",
        |out| with_captions(&fixture("clip.mp4"), out).map_err(|err| err.to_string()),
    )
}

/// The player of `path`, once its picture shows.
fn opened(path: PathBuf) -> Player {
    let mut player = Player::open(Source::File(path), None, options(false, false));
    assert!(wait_until(Duration::from_secs(5), || {
        player.tick();
        player.frame_pts().is_some()
    }));
    player
}

#[test]
fn captions_the_videos_packets_carry_are_a_track_that_shows_them() {
    // Beside a subtitle file.
    let dir = crate::files::test_folder("captions-beside");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("clip.mp4");
    std::fs::copy(captioned(), &path).unwrap();
    let srt = "1\n00:00:00,100 --> 00:00:01,900\nBeside\n";
    std::fs::write(dir.join("clip.srt"), srt).unwrap();
    let mut player = opened(path);
    let tracks: Vec<Track> = player
        .info()
        .unwrap()
        .tracks(TrackKind::Subtitle)
        .cloned()
        .collect();
    let [beside, track] = tracks.as_slice() else {
        panic!("the file's, then the captions': {tracks:?}");
    };
    assert_eq!(
        (track.codec.as_str(), track.title.as_deref(), track.captions),
        ("eia_608", Some("Closed captions"), Some(0))
    );
    assert_eq!(
        track.index, 2,
        "numbered after the media's streams and the file beside it"
    );
    // In the file's place.
    player.select_track(TrackKind::Subtitle, Some(beside.index));
    assert_eq!(subtitles_at(&mut player, 0.6, &["Beside"]), ["Beside"]);
    player.select_track(TrackKind::Subtitle, Some(track.index));
    assert_eq!(subtitles_at(&mut player, 0.2, &[]), Vec::<String>::new());
    assert_eq!(subtitles_at(&mut player, 0.6, &["HI"]), ["HI"]);
    assert_eq!(subtitles_at(&mut player, 1.4, &[]), Vec::<String>::new());
    assert_eq!(subtitles_at(&mut player, 0.56, &["HI"]), ["HI"]);
    // The last picture's, given at the video's end.
    assert_eq!(subtitles_at(&mut player, 1.96, &["OK"]), ["OK"]);
    assert_eq!(
        player.info().unwrap().tracks(TrackKind::Subtitle).count(),
        2,
        "found once"
    );
    // Off, and on again.
    player.select_track(TrackKind::Subtitle, None);
    assert_eq!(subtitles_at(&mut player, 0.5, &[]), Vec::<String>::new());
    player.select_track(TrackKind::Subtitle, Some(track.index));
    assert_eq!(subtitles_at(&mut player, 0.7, &["HI"]), ["HI"]);
    // Picked while the file beside it is still being read, in its place.
    player.select_track(TrackKind::Subtitle, None);
    player.select_track(TrackKind::Subtitle, Some(beside.index));
    player.select_track(TrackKind::Subtitle, Some(track.index));
    assert_eq!(subtitles_at(&mut player, 0.8, &["HI"]), ["HI"]);
}

#[test]
fn video_without_captions_has_no_track_of_them() {
    let player = opened(fixture("clip.mp4"));
    let info = player.info().unwrap();
    assert!(
        info.tracks(TrackKind::Subtitle)
            .all(|track| track.captions.is_none())
    );
}

/// The captioned clip's video stream, its packets in the order they're
/// decoded, and a decoder of its captions.
pub(crate) fn decoding() -> (StreamInfo, Vec<Packet>, SubtitleDecoder) {
    let mut input = ffmpeg_safe::input_file(&captioned()).unwrap();
    let stream = StreamInfo::of(&input.stream(0).unwrap());
    let packets = input.packets().map(|(_, packet)| packet).collect();
    let parameters = ffmpeg_safe::caption_parameters();
    let decoder =
        SubtitleDecoder::new(1, &parameters, stream.time_base, None, None, None, None).unwrap();
    (stream, packets, decoder)
}

/// How many of the clip's packets reach the 15th picture's: the 12th's
/// and 13th's pairs, the caption's start and letters, are given; the
/// 14th's, its end, held till the 16th's is read.
pub(crate) const HOLDING: usize = 15;

/// The texts of the cues `captions` gives of `packets`, `decoder`
/// decoding them, then what's held at their end once `then` is done.
pub(crate) fn given(
    captions: &mut VideoCaptions,
    packets: &[Packet],
    decoder: &mut SubtitleDecoder,
    then: impl FnOnce(&mut VideoCaptions),
) -> Vec<String> {
    let mut texts = Vec::new();
    let mut text = |cue: subtitles::Cue| {
        let content = cue.content.iter().flat_map(|content| &content.texts);
        texts.extend(content.map(|text| text.text.clone()));
    };
    for packet in packets {
        captions.read(packet, Some(&mut *decoder), 0.0, &mut text);
    }
    then(captions);
    captions.finish(Some(decoder), 0.0, text);
    texts
}

#[test]
fn whats_held_goes_with_a_seek_or_a_packet_read_unpicked() {
    let (stream, packets, mut decoder) = decoding();
    let mut captions = VideoCaptions::of(&stream).unwrap();
    assert_eq!(
        given(&mut captions, &packets[..HOLDING], &mut decoder, |_| {}),
        ["HI"]
    );
    let mut captions = VideoCaptions::of(&stream).unwrap();
    let reset = given(
        &mut captions,
        &packets[..HOLDING],
        &mut decoder,
        VideoCaptions::reset,
    );
    assert_eq!(reset, Vec::<String>::new());
    let mut captions = VideoCaptions::of(&stream).unwrap();
    let unpicked = given(
        &mut captions,
        &packets[..HOLDING],
        &mut decoder,
        |captions| {
            captions.read(&packets[HOLDING], None, 0.0, |_| panic!("unpicked"));
        },
    );
    assert_eq!(unpicked, Vec::<String>::new());
}
