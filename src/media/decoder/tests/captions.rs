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
use crate::ui::testing::{fixture, sample};
use subtitles::captions::Kind;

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

/// A window shown, one row of 32 across, its bottom middle at the
/// grid's.
const WINDOW: [u8; 7] = [0x98, 0x20, 74, 105, 0x70, 31, 0x09];

/// The DTVCC packets' triplets a picture carries before its pair, by when
/// it shows: a window of "Hello" shown at the 14th picture, its packet
/// across the 12th to it, so read whole once they're in the order they
/// show in; a window that isn't there cleared at the 20th, which changes
/// nothing; deleted at the 26th; one of "Bye" shown at the last; else a
/// packet of nothing, as broadcasts carry, which would keep FFmpeg's 608
/// decoder to the other field if it were given it.
fn dtvcc(shown: usize) -> Vec<[u8; 3]> {
    let hello = dtvcc_packet(0, &[&WINDOW[..], b"Hello"].concat());
    match shown {
        11 => hello[..3].to_vec(),
        12 => hello[3..5].to_vec(),
        13 => hello[5..].to_vec(),
        19 => dtvcc_packet(1, &[0x88, 0x02]),
        25 => dtvcc_packet(2, &[0x8C, 0xFF]),
        49 => dtvcc_packet(3, &[&WINDOW[..], b"Bye"].concat()),
        _ => vec![[0xFF, 0x01, 0x00]],
    }
}

/// The triplets of a DTVCC packet numbered `sequence` of service 1's
/// `block`.
fn dtvcc_packet(sequence: u8, block: &[u8]) -> Vec<[u8; 3]> {
    let mut data = vec![0, 1 << 5 | u8::try_from(block.len()).unwrap()];
    data.extend(block);
    if data.len() % 2 == 1 {
        data.push(0);
    }
    data[0] = sequence << 6 | u8::try_from(data.len() / 2).unwrap();
    data.chunks(2)
        .enumerate()
        .map(|(at, pair)| [if at == 0 { 0xFF } else { 0xFE }, pair[0], pair[1]])
        .collect()
}

/// An SEI NAL unit of A/53's captions, holding `triplets`.
fn sei(triplets: &[[u8; 3]]) -> Vec<u8> {
    let count = u8::try_from(triplets.len()).unwrap();
    let start = [
        0xB5,
        0x00,
        0x31,
        b'G',
        b'A',
        b'9',
        b'4',
        3,
        0x40 | count,
        0xFF,
    ];
    let payload = [&start[..], &triplets.concat(), &[0xFF]].concat();
    let size = u8::try_from(payload.len()).unwrap();
    [&[0x06, 4, size][..], &payload, &[0x80]].concat()
}

/// `from`'s picture, each with an SEI of its DTVCC triplets and pair
/// before its slices, into `to`. Its B-frames are decoded out of the order they show in, so its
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
        let unit = sei(&[dtvcc(shown), vec![pair(shown)]].concat());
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

/// clip.mp4's picture with A/53's captions in its SEI: 608's "HI" and
/// 708's "Hello" from 0.52 s till 1 s, "OK" and "Bye" from 1.96 s.
/// `script/make-fixtures` keeps it as `clip-eia608.mp4`.
pub(crate) fn captioned() -> PathBuf {
    made_in(
        &kept(),
        "captions.mp4",
        "clip.mp4's picture with A/53 captions: 608's HI from its 14th picture to its 26th, OK from its 50th; 708's Hello and Bye then too, a window not there cleared at its 20th, each picture's DTVCC first",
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
    // 708's once a packet of them is read whole.
    let subtitles = |player: &Player| player.info().unwrap().tracks(TrackKind::Subtitle).count();
    assert!(wait_until(Duration::from_secs(5), || {
        player.tick();
        subtitles(&player) == 3
    }));
    let tracks: Vec<Track> = player
        .info()
        .unwrap()
        .tracks(TrackKind::Subtitle)
        .cloned()
        .collect();
    let [beside, track, dtvcc] = tracks.as_slice() else {
        panic!("the file's, then the captions' of each kind: {tracks:?}");
    };
    let named = |track: &Track| {
        (
            track.codec.clone(),
            track.title.clone().unwrap_or_default(),
            track.captions,
        )
    };
    assert_eq!(
        [named(track), named(dtvcc)],
        [
            (
                "eia_608".into(),
                "Closed captions".into(),
                Some((0, Kind::Cea608))
            ),
            (
                "cea_708".into(),
                "Closed captions (CEA-708)".into(),
                Some((0, Kind::Cea708))
            ),
        ]
    );
    assert_eq!(
        (track.index, dtvcc.index),
        (2, 3),
        "numbered after the media's streams and the file beside it, as they're found"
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
    assert_eq!(subtitles(&player), 3, "found once");
    // 708's in 608's place, its windows shown as they're written.
    player.select_track(TrackKind::Subtitle, Some(dtvcc.index));
    assert_eq!(subtitles_at(&mut player, 0.6, &["Hello"]), ["Hello"]);
    assert_eq!(subtitles_at(&mut player, 1.4, &[]), Vec::<String>::new());
    assert_eq!(subtitles_at(&mut player, 1.96, &["Bye"]), ["Bye"]);
    player.select_track(TrackKind::Subtitle, Some(track.index));
    assert_eq!(subtitles_at(&mut player, 0.6, &["HI"]), ["HI"]);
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
    decoding_of(&captioned())
}

/// The video stream of the file at `path`, alone in it, its packets in
/// the order they're decoded, and a decoder of its captions.
fn decoding_of(path: &Path) -> (StreamInfo, Vec<Packet>, SubtitleDecoder) {
    let mut input = ffmpeg_safe::input_file(path).unwrap();
    let stream = StreamInfo::of(&input.stream(0).unwrap());
    let packets = input.packets().map(|(_, packet)| packet).collect();
    let parameters = ffmpeg_safe::caption_parameters();
    let decoder =
        SubtitleDecoder::new(1, &parameters, stream.time_base, None, None, None, None).unwrap();
    (stream, packets, decoder)
}

/// `packet` read by `captions`, `decoder` playing its captions, as the
/// player reads them: each kind found numbered after the video's stream.
pub(crate) fn read(
    captions: &mut VideoCaptions,
    packet: &Packet,
    decoder: Option<&mut SubtitleDecoder>,
    cue: impl FnMut(subtitles::Cue),
) {
    captions.read(packet, decoder, 0.0, cue);
    while captions.number(1).is_some() {}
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
        read(captions, packet, Some(&mut *decoder), &mut text);
    }
    then(captions);
    captions.finish(Some(decoder), 0.0, text);
    texts
}

#[test]
fn each_kind_is_a_track_once_a_packet_carries_it_numbered_as_found() {
    let (stream, packets, _) = decoding();
    let mut captions = VideoCaptions::of(&stream).unwrap();
    let packet = |triplets: &[[u8; 3]]| {
        let unit = sei(triplets);
        let length = u32::try_from(unit.len()).unwrap().to_be_bytes();
        Packet::copy(&[&length[..], &unit].concat())
    };
    // A DTVCC packet of nothing alone: neither.
    captions.read(&packet(&[[0xFF, 0x01, 0x00]]), None, 0.0, |_| {});
    assert_eq!(captions.number(5), None);
    // 708's once service 1 writes, before 608's.
    let written = dtvcc_packet(0, &[&WINDOW[..], b"a"].concat());
    captions.read(&packet(&written), None, 0.0, |_| {});
    assert_eq!(captions.number(5), Some((5, Kind::Cea708)));
    assert_eq!(captions.number(5), None);
    captions.read(&packet(&[pair(0)]), None, 0.0, |_| {});
    assert_eq!(captions.number(5), Some((6, Kind::Cea608)));
    // Each found once.
    for packet in &packets {
        captions.read(packet, None, 0.0, |_| {});
    }
    assert_eq!(captions.number(5), None);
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

#[test]
fn scte_20s_captions_in_mpeg_2s_user_data_roll_up_as_ffmpeg_reads_them() {
    let Some(path) = sample("scte20.ts") else {
        return;
    };
    let (stream, packets, mut decoder) = decoding_of(&path);
    let mut captions = VideoCaptions::of(&stream).unwrap();
    let texts = given(&mut captions, &packets, &mut decoder, |_| {});
    // Written a few letters at a time, rolling up a row as each fills,
    // to what FFmpeg gives once each is, a hard space and all.
    assert_eq!(texts[..3], ["B", "BESIDES", "BESIDES T"]);
    let mut rest = texts.iter();
    for shown in [
        "BESIDES THE",
        "\u{a0}BESIDES THE\nSPENDING AND THIS, IS THAT CAR",
        "SPENDING AND THIS, IS THAT CAR\nMANUFACTURERS ARE ABOUT AS",
    ] {
        assert!(rest.any(|text| text == shown), "{shown:?} in {texts:?}");
    }
}
