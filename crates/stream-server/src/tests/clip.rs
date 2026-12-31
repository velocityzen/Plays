use std::io::{self, Cursor, SeekFrom};
use std::path::Path;
use std::sync::Mutex;

use ffmpeg::codec::Id;
use ffmpeg::frame;

use super::*;
use crate::VideoCodec;
use crate::testing::{encodes_here, ffmpeg as tool};

/// The bytes of a clip, kept once its writer is gone.
#[derive(Clone, Default)]
pub(super) struct Bytes(pub(super) Arc<Mutex<Cursor<Vec<u8>>>>);

impl Write for Bytes {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for Bytes {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.0.lock().unwrap().seek(to)
    }
}

/// A disk with room for so many bytes.
struct Disk {
    written: Bytes,
    room: usize,
}

impl Write for Disk {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.room = (self.room.checked_sub(bytes.len()))
            .ok_or_else(|| io::Error::from_raw_os_error(libc::ENOSPC))?;
        self.written.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for Disk {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.written.seek(to)
    }
}

/// A folder of a test's own, gone after it.
pub(super) struct Folder(pub(super) PathBuf);

impl Folder {
    pub(super) fn new(name: &str) -> Self {
        let name = format!("plays-clip-{}-{name}", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    /// A file that the ffmpeg tool makes with `args`.
    pub(super) fn made(&self, name: &str, args: &[&str]) -> PathBuf {
        let path = self.0.join(name);
        let made = tool()
            .args(["-hide_banner", "-loglevel", "error", "-y"])
            .args(args)
            .arg(&path)
            .status()
            .expect("the ffmpeg tool runs");
        assert!(made.success(), "{name}");
        path
    }

    pub(super) fn written(&self, name: &str, text: &str) -> String {
        let path = self.0.join(name);
        std::fs::write(&path, text).unwrap();
        path.to_str().unwrap().to_owned()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// Six seconds of 25 frames a second, each of a gray of its own, and a tone.
pub(super) const PICTURE: [&str; 4] = [
    "-f",
    "lavfi",
    "-i",
    "nullsrc=s=640x360:r=25:d=6,format=yuv420p,geq=lum='20+N':cb=128:cr=128",
];
pub(super) const TONE: [&str; 4] = ["-f", "lavfi", "-i", "sine=r=48000:d=6"];
/// Keyframes 2 seconds apart, and frames that need later ones.
pub(super) const H264: [&str; 8] = [
    "-c:v",
    "libx264",
    "-g",
    "50",
    "-bf",
    "3",
    "-x264-params",
    "scenecut=0:b-adapt=0:b-pyramid=normal",
];

/// HEVC in HDR10.
const HDR10: [&str; 6] = [
    "-pix_fmt",
    "yuv420p10le",
    "-c:v",
    "libx265",
    "-x265-params",
    "log-level=none:keyint=25:hdr10=1:colorprim=bt2020:transfer=smpte2084:\
     colormatrix=bt2020nc:master-display=\
     G(13250,34500)B(7500,3000)R(34000,16000)WP(15635,16450)L(10000000,1):max-cll=1000,400",
];

pub(super) fn args<'a>(parts: &[&[&'a str]]) -> Vec<&'a str> {
    parts.concat()
}

/// Such a video with sound, as `name`.
pub(super) fn video(folder: &Folder, name: &str) -> PathBuf {
    folder.made(name, &args(&[&PICTURE, &TONE, &H264, &["-c:a", "aac"]]))
}

/// A packet read from a file.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Read {
    pub(super) at: f64,
    pub(super) length: f64,
    pub(super) key: bool,
    pub(super) data: Vec<u8>,
}

/// A stream read from a file.
pub(super) struct Track {
    pub(super) kind: media::Type,
    pub(super) id: Id,
    pub(super) packets: Vec<Read>,
}

pub(super) fn read(path: &Path) -> Vec<Track> {
    let mut input = ffmpeg_safe::input_file(path).unwrap();
    let mut tracks: Vec<Track> = (input.streams())
        .map(|stream| Track {
            kind: stream.parameters().medium(),
            id: stream.parameters().id(),
            packets: Vec::new(),
        })
        .collect();
    for (stream, packet) in input.packets() {
        let time_base = f64::from(stream.time_base());
        tracks[stream.index()].packets.push(Read {
            at: packet.pts().unwrap() as f64 * time_base,
            length: packet.duration() as f64 * time_base,
            key: packet.is_key(),
            data: packet.data().unwrap_or_default().to_vec(),
        });
    }
    tracks
}

pub(super) fn of_kind(tracks: &[Track], kind: media::Type) -> &Track {
    tracks.iter().find(|track| track.kind == kind).unwrap()
}

pub(super) fn opened(request: ClipRequest) -> Clip {
    Clip::open(request, Arc::default(), |_| {
        panic!("a file is read at once")
    })
    .unwrap()
}

/// `clip`, saved to a file in `folder`.
pub(super) fn saved(folder: &Folder, clip: &Clip, way: ClipWay) -> (Saved, PathBuf) {
    let format = clip.format(way).unwrap();
    saved_as(folder, clip, way, format)
}

fn saved_as(folder: &Folder, clip: &Clip, way: ClipWay, format: ClipFormat) -> (Saved, PathBuf) {
    let bytes = Bytes::default();
    let saved = clip.save(way, format, bytes.clone(), |_| {}).unwrap();
    let path = (folder.0).join(format!("saved.{}", format.extension(clip.has_video())));
    std::fs::write(&path, bytes.0.lock().unwrap().get_ref()).unwrap();
    (saved, path)
}

/// The packets of `whole` that `part` has, and how much earlier they are
/// there: the same for all.
fn shift(whole: &Track, part: &Track) -> f64 {
    assert!(!part.packets.is_empty());
    let first = &part.packets[0];
    let start = (whole.packets.iter())
        .position(|packet| packet.data == first.data)
        .expect("a packet of the file");
    let by = whole.packets[start].at - first.at;
    for (whole, part) in whole.packets[start..].iter().zip(&part.packets) {
        assert_eq!(whole.data.len(), part.data.len(), "at {} s", part.at);
        assert_eq!(whole.data, part.data, "at {} s", part.at);
        assert!((whole.at - part.at - by).abs() < 0.0021, "at {} s", part.at);
    }
    by
}

/// The frames of the video in `path`: when each shows, and its gray.
pub(super) fn frames(path: &Path) -> Vec<(f64, u8)> {
    let mut input = ffmpeg_safe::input_file(path).unwrap();
    let stream = input.streams().best(media::Type::Video).unwrap();
    let (index, time_base) = (stream.index(), f64::from(stream.time_base()));
    let mut decoder = ffmpeg::codec::Context::from_parameters(stream.parameters())
        .unwrap()
        .decoder()
        .video()
        .unwrap();
    let mut frames = Vec::new();
    let mut take = |decoder: &mut ffmpeg::decoder::Video| {
        let mut frame = frame::Video::empty();
        while decoder.receive_frame(&mut frame).is_ok() {
            let (grays, stride) = ffmpeg_safe::plane(&frame, 0).unwrap();
            let middle = stride * (frame.height() as usize / 2) + 320;
            frames.push((frame.pts().unwrap() as f64 * time_base, grays[middle]));
        }
    };
    let packets: Vec<Packet> = (input.packets())
        .filter(|(stream, _)| stream.index() == index)
        .map(|(_, packet)| packet)
        .collect();
    for packet in packets {
        decoder.send_packet(&packet).unwrap();
        take(&mut decoder);
    }
    decoder.send_eof().unwrap();
    take(&mut decoder);
    frames
}

/// `PICTURE` with grays far apart, which an encoder does not take for the same,
/// again after each 25 frames.
const STEPS: [&str; 4] = [
    "-f",
    "lavfi",
    "-i",
    "nullsrc=s=640x360:r=25:d=6,format=yuv420p,geq=lum='20+mod(N,25)*8':cb=128:cr=128",
];

/// Which frame of `PICTURE` has this gray.
fn frame_of(gray: u8) -> i64 {
    i64::from(gray) - 20
}

#[test]
fn a_copy_has_the_packets_of_the_file_from_the_keyframe_before_it() {
    let folder = Folder::new("copy");
    for name in ["a.mp4", "a.mkv", "a.mov"] {
        let file = video(&folder, name);
        let clip = opened(ClipRequest::new(file.clone(), 2.5, 4.5));
        assert_eq!(clip.format(ClipWay::AsItIs), Some(ClipFormat::Mp4));
        assert!((clip.starts(ClipWay::AsItIs) - 2.0).abs() < 0.002, "{name}");
        assert!((clip.starts(ClipWay::Exact) - 2.5).abs() < 1e-9);
        for format in ClipFormat::ALL {
            let (saved, path) = saved_as(&folder, &clip, ClipWay::AsItIs, format);
            assert!((saved.from - 2.0).abs() < 0.002, "{name}: {saved:?}");
            // As far as the last frame needs, a group of four at the most.
            assert!((4.5..4.7).contains(&saved.to), "{name}: {saved:?}");
            assert_eq!(saved.left_out, 0);
            let (whole, part) = (read(&file), read(&path));
            let by = |kind| shift(of_kind(&whole, kind), of_kind(&part, kind));
            let (video, sound) = (by(media::Type::Video), by(media::Type::Audio));
            assert!((video - sound).abs() < 0.0021, "{name}: {video} {sound}");
            // No frame is missing, and none is there twice.
            let shown: Vec<i64> = frames(&path).iter().map(|(_, y)| frame_of(*y)).collect();
            let last = (saved.to * 25.0).round() as i64;
            assert_eq!(shown, (50..last).collect::<Vec<_>>(), "{name} {format:?}");
            // The sound is there from the start to the end.
            let sound = &of_kind(&part, media::Type::Audio).packets;
            let (first, last) = (&sound[0], sound.last().unwrap());
            assert!(first.at < 0.03, "{name}: {}", first.at);
            let ends = last.at + last.length;
            assert!((ends - (saved.to - saved.from)).abs() < 0.05, "{ends}");
        }
    }
}

#[test]
fn a_part_with_no_keyframe_in_it_is_copied_from_the_one_before() {
    let folder = Folder::new("no-keyframe");
    let clip = opened(ClipRequest::new(video(&folder, "a.mp4"), 2.6, 2.8));
    let (saved, path) = saved(&folder, &clip, ClipWay::AsItIs);
    assert!((saved.from - 2.0).abs() < 0.002, "{saved:?}");
    let shown = frames(&path);
    assert_eq!(frame_of(shown[0].1), 50);
    assert!(shown.len() >= 20, "{}", shown.len());
}

#[test]
fn a_copy_from_the_start_or_to_the_end_has_all_there_is() {
    let folder = Folder::new("ends");
    let file = video(&folder, "a.mp4");
    let clip = opened(ClipRequest::new(file.clone(), 0.0, 100.0));
    let (saved, path) = saved(&folder, &clip, ClipWay::AsItIs);
    assert!(saved.from.abs() < 0.03, "{saved:?}");
    assert!((saved.to - 6.0).abs() < 0.05, "{saved:?}");
    let (whole, part) = (read(&file), read(&path));
    for kind in [media::Type::Video, media::Type::Audio] {
        let (whole, part) = (of_kind(&whole, kind), of_kind(&part, kind));
        shift(whole, part);
        assert!(whole.packets.len() - part.packets.len() <= 1, "{kind:?}");
    }
}

/// The sound of an MPEG-TS file starts before its first keyframe, and FFmpeg
/// seeks there to any packet.
#[test]
fn a_copy_from_the_start_of_mpeg_ts_starts_at_its_first_keyframe() {
    let folder = Folder::new("ts-start");
    let clip = opened(ClipRequest::new(video(&folder, "a.ts"), 0.0, 1.0));
    let (saved, path) = saved(&folder, &clip, ClipWay::AsItIs);
    assert!((0.0..0.05).contains(&saved.from), "{saved:?}");
    assert_eq!(frame_of(frames(&path)[0].1), 0);
}

/// A keyframe can be shown after frames that come after it and need those
/// before it. Those are not in the clip.
#[test]
fn a_copy_leaves_out_frames_that_need_what_it_does_not_have() {
    let folder = Folder::new("open-gop");
    let open = [
        "-c:v",
        "libx264",
        "-g",
        "50",
        "-bf",
        "3",
        "-x264-params",
        "scenecut=0:b-adapt=0:open-gop=1",
    ];
    for name in ["a.mkv", "a.ts"] {
        let file = folder.made(name, &args(&[&PICTURE, &TONE, &open, &["-c:a", "aac"]]));
        let clip = opened(ClipRequest::new(file, 3.0, 5.0));
        let (saved, path) = saved(&folder, &clip, ClipWay::AsItIs);
        assert!(saved.from > 1.5 && saved.from <= 3.001, "{saved:?}");
        let shown: Vec<i64> = frames(&path).iter().map(|(_, y)| frame_of(*y)).collect();
        // The first keyframe of a group is the 50th frame.
        let expected: Vec<i64> = (50..50 + shown.len() as i64).collect();
        assert_eq!(shown, expected, "{name}");
        assert!(shown.len() as f64 / 25.0 >= 5.0 - saved.from, "{name}");
    }
}

#[test]
fn an_exact_clip_starts_and_ends_at_the_frames_asked_for() {
    if !encodes_here(VideoCodec::H264, false) {
        return;
    }
    let folder = Folder::new("exact");
    let file = folder.made("a.mp4", &args(&[&STEPS, &TONE, &H264, &["-c:a", "aac"]]));
    // 2.52 s is when frame 63 shows, and 3.71 s is in the middle of frame 92.
    let clip = opened(ClipRequest::new(file.clone(), 2.52, 3.71));
    assert!(clip.can_be_exact());
    for format in ClipFormat::ALL {
        let (saved, path) = saved_as(&folder, &clip, ClipWay::Exact, format);
        assert!((saved.from - 2.52).abs() < 0.002, "{saved:?}");
        assert!((saved.to - 3.71).abs() < 0.002, "{saved:?}");
        let shown = frames(&path);
        assert_eq!(shown.len(), 30, "{format:?}");
        for (n, (at, gray)) in shown.iter().enumerate() {
            let step = (f64::from(*gray) - 20.0) / 8.0;
            assert_eq!(step.round() as usize, (63 + n) % 25, "{format:?}: {at}");
            let expected = shown[0].0 + n as f64 / 25.0;
            assert!((at - expected).abs() < 0.002, "{format:?}: {at}");
        }
        // The sound is copied, and moved by as much as the picture.
        let (whole, part) = (read(&file), read(&path));
        let sound = shift(
            of_kind(&whole, media::Type::Audio),
            of_kind(&part, media::Type::Audio),
        );
        assert!((sound - (2.52 - shown[0].0)).abs() < 0.003, "{sound}");
        let last = of_kind(&part, media::Type::Audio).packets.last().unwrap();
        let ends = last.at + last.length - shown[0].0;
        assert!((ends - 1.19).abs() < 0.05, "{format:?}: {ends}");
    }
}

/// What was on the screen at the start is what the clip starts with.
#[test]
fn an_exact_clip_from_between_two_frames_starts_with_the_first_of_them() {
    if !encodes_here(VideoCodec::H264, false) {
        return;
    }
    let folder = Folder::new("between");
    let file = folder.made("a.mkv", &args(&[&STEPS, &H264]));
    let clip = opened(ClipRequest::new(file, 2.555, 3.0));
    let (saved, path) = saved(&folder, &clip, ClipWay::Exact);
    assert!((saved.from - 2.52).abs() < 0.002, "{saved:?}");
    let shown = frames(&path);
    assert_eq!(shown.len(), 12);
    assert!((shown[1].0 - shown[0].0 - 0.04).abs() < 0.002, "{shown:?}");
}

/// The screen shows one frame from 1.96 to 4 s here, as a recording of a
/// screen where nothing moves does.
#[test]
fn a_part_of_one_long_frame_is_that_frame() {
    let folder = Folder::new("still");
    let still = ["-vf", "select='lt(t,1.99)+gte(t,3.99)'", "-fps_mode", "vfr"];
    let file = folder.made(
        "a.mp4",
        &args(&[&STEPS, &TONE, &still, &H264, &["-c:a", "aac"]]),
    );
    let clip = opened(ClipRequest::new(file, 2.5, 3.5));
    let sound = |path: &Path| {
        let sound = read(path);
        let packets = &of_kind(&sound, media::Type::Audio).packets;
        let last = packets.last().unwrap();
        last.at + last.length - packets[0].at
    };
    if encodes_here(VideoCodec::H264, false) {
        let (saved, path) = saved(&folder, &clip, ClipWay::Exact);
        assert!((2.4..2.501).contains(&saved.from), "{saved:?}");
        assert!((saved.to - 3.5).abs() < 0.002, "{saved:?}");
        let video = read(&path);
        let video = &of_kind(&video, media::Type::Video).packets;
        assert_eq!(video.len(), 1);
        let expected = saved.to - saved.from;
        assert!((video[0].length - expected).abs() < 0.01, "{expected}");
        assert!((sound(&path) - expected).abs() < 0.05);
    }
    // The frame of a copy does not show for longer than the part, either.
    let (saved, path) = saved(&folder, &clip, ClipWay::AsItIs);
    assert!((saved.to - 3.5).abs() < 0.002, "{saved:?}");
    assert!((sound(&path) - (saved.to - saved.from)).abs() < 0.05);
}

#[test]
fn an_exact_clip_has_the_changes_to_the_picture() {
    if !encodes_here(VideoCodec::H264, false) {
        return;
    }
    let folder = Folder::new("adjusted");
    let clip = opened(ClipRequest {
        adjustments: Some(Adjustments {
            turns: 1,
            ..Adjustments::default()
        }),
        ..ClipRequest::new(video(&folder, "a.mp4"), 1.0, 2.0)
    });
    let (_, path) = saved(&folder, &clip, ClipWay::Exact);
    let size = |path: &Path| {
        let input = ffmpeg_safe::input_file(path).unwrap();
        let video = input.streams().best(media::Type::Video).unwrap();
        ffmpeg_safe::coded_size(&video.parameters()).unwrap()
    };
    assert_eq!(size(&path), (360, 640));
    // A copy cannot have them.
    let (_, path) = saved(&folder, &clip, ClipWay::AsItIs);
    assert_eq!(size(&path), (640, 360));
}

/// Subtitles of 1–2 s, 2.5–3 s and 4–5.5 s.
const SRT: &str = "1\n00:00:01,000 --> 00:00:02,000\nOne\n\n\
                   2\n00:00:02,500 --> 00:00:03,000\nTwo\n\n\
                   3\n00:00:04,000 --> 00:00:05,500\nThree\n\n";

#[test]
fn both_ways_have_the_delays_and_all_the_subtitles_that_show() {
    let folder = Folder::new("delays");
    let srt = folder.written("s.srt", SRT);
    let subtitles = ["-i", &srt, "-map", "0", "-map", "1", "-map", "2"];
    let codecs = ["-c:a", "flac", "-c:s", "srt"];
    let file = folder.made(
        "a.mkv",
        &args(&[&PICTURE, &TONE, &subtitles, &H264, &codecs]),
    );
    let clip = opened(ClipRequest {
        audio_delay: 0.5,
        subtitle_delay: -0.25,
        ..ClipRequest::new(file.clone(), 2.0, 4.5)
    });
    let mut ways = vec![ClipWay::AsItIs];
    if encodes_here(VideoCodec::H264, false) {
        ways.push(ClipWay::Exact);
    }
    let whole = read(&file);
    for way in ways {
        // MP4 has no room for SRT as it is.
        assert_eq!(clip.format(way), Some(ClipFormat::Mkv));
        assert_eq!(clip.left_out(way, ClipFormat::Mp4), Some(1));
        let (saved, path) = saved(&folder, &clip, way);
        assert_eq!(saved.left_out, 0);
        let part = read(&path);
        let start = of_kind(&part, media::Type::Video).packets[0].at;
        let sound = shift(
            of_kind(&whole, media::Type::Audio),
            of_kind(&part, media::Type::Audio),
        );
        assert!((sound - (1.5 - start)).abs() < 0.003, "{way:?}: {sound}");
        let subtitles: Vec<(String, f64, f64)> = (of_kind(&part, media::Type::Subtitle).packets)
            .iter()
            .map(|packet| {
                let text = String::from_utf8(packet.data.clone()).unwrap();
                (text, packet.at - start, packet.length)
            })
            .collect();
        // The first ends at 1.75 s, before it. The last is cut at its end.
        assert_eq!(subtitles.len(), 2, "{way:?}: {subtitles:?}");
        let (two, three) = (&subtitles[0], &subtitles[1]);
        assert!(two.0 == "Two" && (two.1 - 0.25).abs() < 0.003, "{two:?}");
        assert!((two.2 - 0.5).abs() < 0.003, "{two:?}");
        let ends = saved.to - saved.from;
        assert!(
            three.0 == "Three" && (three.1 - 1.75).abs() < 0.003,
            "{three:?}"
        );
        assert!((three.1 + three.2 - ends).abs() < 0.05, "{three:?} {ends}");
    }
}

#[test]
fn a_subtitle_that_started_before_the_clip_shows_from_its_start() {
    let folder = Folder::new("started");
    let srt = folder.written("s.srt", SRT);
    let subtitles = ["-i", &srt, "-map", "0", "-map", "1"];
    let codecs = ["-c:s", "mov_text"];
    let file = folder.made("a.mp4", &args(&[&PICTURE, &subtitles, &H264, &codecs]));
    let clip = opened(ClipRequest {
        subtitle_speed: 1.5,
        ..ClipRequest::new(file, 4.0, 5.0)
    });
    // It shows from 3.75 to 4.5 s, half as long again as it says.
    assert_eq!(clip.format(ClipWay::AsItIs), Some(ClipFormat::Mp4));
    let (_, path) = saved(&folder, &clip, ClipWay::AsItIs);
    let part = read(&path);
    let shown: Vec<&Read> = (of_kind(&part, media::Type::Subtitle).packets.iter())
        .filter(|packet| packet.data.ends_with(b"Two"))
        .collect();
    assert_eq!(shown.len(), 1);
    assert!(shown[0].at.abs() < 0.003, "{}", shown[0].at);
    assert!((shown[0].length - 0.5).abs() < 0.003, "{}", shown[0].length);
}

/// Styled subtitles look wrong without the fonts that the file has for them.
#[test]
fn a_clip_has_the_fonts_of_its_styled_subtitles() {
    let folder = Folder::new("fonts");
    let srt = folder.written("s.srt", SRT);
    let font = folder.written("a.ttf", "the bytes of a font");
    let subtitles = ["-i", &srt, "-map", "0", "-map", "1", "-c:s", "ass"];
    let attached = ["-attach", &font, "-metadata:s:t", "mimetype=font/ttf"];
    let file = folder.made("a.mkv", &args(&[&PICTURE, &subtitles, &H264, &attached]));
    let clip = opened(ClipRequest::new(file, 1.0, 2.0));
    assert_eq!(clip.format(ClipWay::AsItIs), Some(ClipFormat::Mkv));
    for format in [ClipFormat::Mkv, ClipFormat::Mp4] {
        let (_, path) = saved_as(&folder, &clip, ClipWay::AsItIs, format);
        let fonts = ffmpeg_safe::attached_fonts(&ffmpeg_safe::input_file(&path).unwrap());
        // Without the subtitles, there is nothing to have them for.
        let expected = (format == ClipFormat::Mkv).then(|| b"the bytes of a font".to_vec());
        assert_eq!(fonts, expected.into_iter().collect::<Vec<_>>());
    }
}

#[test]
fn a_format_that_holds_every_track_is_picked() {
    let folder = Folder::new("formats");
    let picture: &[&str] = &PICTURE;
    let tone: &[&str] = &TONE;
    let prores = ["-c:v", "prores_ks", "-c:a", "pcm_s16le"];
    let made = |name: &str, parts: &[&[&str]]| {
        let clip = opened(ClipRequest::new(folder.made(name, &args(parts)), 1.0, 2.0));
        let format = clip.format(ClipWay::AsItIs).unwrap();
        let (saved, path) = saved(&folder, &clip, ClipWay::AsItIs);
        assert_eq!(saved.left_out, 0, "{name}");
        let ids: Vec<Id> = read(&path).iter().map(|track| track.id).collect();
        (format, format.extension(clip.has_video()), ids)
    };
    assert_eq!(
        made("a.mov", &[picture, tone, &prores]),
        (ClipFormat::Mov, "mov", vec![Id::PRORES, Id::PCM_S16LE])
    );
    assert_eq!(
        made("a.m4a", &[tone, &["-c:a", "aac"]]),
        (ClipFormat::Mp4, "m4a", vec![Id::AAC])
    );
    assert_eq!(
        made("a.flac", &[tone, &["-c:a", "flac"]]),
        (ClipFormat::Mp4, "m4a", vec![Id::FLAC])
    );
    let hevc = [
        "-c:v",
        "libx265",
        "-x265-params",
        "log-level=none:keyint=25",
    ];
    assert_eq!(
        made("a.ts", &[picture, tone, &hevc, &["-c:a", "ac3"]]),
        (ClipFormat::Mp4, "mp4", vec![Id::HEVC, Id::AC3])
    );
}

/// Matroska has no name of its own for such a codec, and takes the one of AVI.
#[test]
fn a_codec_of_avi_goes_in_mkv() {
    let folder = Folder::new("clip-avi");
    let coded = ["-c:v", "huffyuv", "-c:a", "wmav2"];
    let file = folder.made("clip.avi", &args(&[&PICTURE, &TONE, &coded]));
    let clip = opened(ClipRequest::new(file.clone(), 1.0, 2.0));
    assert_eq!(clip.format(ClipWay::AsItIs), Some(ClipFormat::Mkv));
    let (_, saved) = saved(&folder, &clip, ClipWay::AsItIs);
    let (whole, part) = (read(&file), read(&saved));
    for (kind, id) in [
        (media::Type::Video, Id::HUFFYUV),
        (media::Type::Audio, Id::WMAV2),
    ] {
        assert_eq!(of_kind(&part, kind).id, id);
        shift(of_kind(&whole, kind), of_kind(&part, kind));
    }
}

/// Apple's players take HEVC only with the tag `hvc1`, and the parameter sets
/// in the header.
#[test]
fn hevc_goes_in_mp4_as_players_want_it() {
    let folder = Folder::new("hevc");
    let file = folder.made("a.mkv", &args(&[&PICTURE, &HDR10]));
    let clip = opened(ClipRequest::new(file, 1.0, 2.0));
    let (_, path) = saved(&folder, &clip, ClipWay::AsItIs);
    let input = ffmpeg_safe::input_file(&path).unwrap();
    let parameters = input.stream(0).unwrap().parameters();
    let tag = ffmpeg_safe::codec_tag(&parameters).to_le_bytes();
    assert_eq!(&tag, b"hvc1");
    let record = ffmpeg_safe::extradata(&parameters);
    assert!(!crate::hvcc::lacks_parameter_sets(record));
    let media = MediaInfo::read(&input, "a.mp4");
    let video = media.video(0).unwrap();
    assert_eq!((video.hdr, video.bit_depth), (Some(crate::Hdr::Hdr10), 10));
}

#[test]
fn a_turned_picture_stays_turned() {
    let folder = Folder::new("turned");
    let plain = folder.made("plain.mp4", &args(&[&PICTURE, &H264]));
    let plain = plain.to_str().unwrap();
    let file = folder.made(
        "a.mp4",
        &["-display_rotation", "90", "-i", plain, "-c", "copy"],
    );
    let own = |path: &Path| {
        let input = ffmpeg_safe::input_file(path).unwrap();
        let media = MediaInfo::read(&input, "a.mp4");
        media.video(0).unwrap().own
    };
    assert_ne!(own(&file).turns, 0);
    let clip = opened(ClipRequest::new(file.clone(), 1.0, 2.0));
    for format in ClipFormat::ALL {
        let (_, path) = saved_as(&folder, &clip, ClipWay::AsItIs, format);
        assert_eq!(own(&path), own(&file), "{format:?}");
    }
}

#[test]
fn a_clip_has_the_tags_of_the_file_and_the_chapters_in_it() {
    let folder = Folder::new("about");
    let about = folder.written(
        "about.txt",
        ";FFMETADATA1\ntitle=A Film\ntimecode=01:00:00:00\n\
         [CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=1500\ntitle=First\n\
         [CHAPTER]\nTIMEBASE=1/1000\nSTART=1500\nEND=2500\ntitle=Second\n\
         [CHAPTER]\nTIMEBASE=1/1000\nSTART=2500\nEND=6000\ntitle=Third\n",
    );
    let map = [
        "-i",
        &about,
        "-map_metadata",
        "2",
        "-map_chapters",
        "2",
        "-map",
        "0",
        "-map",
        "1",
        "-metadata:s:a:0",
        "language=fra",
    ];
    let file = folder.made(
        "a.mkv",
        &args(&[&PICTURE, &TONE, &map, &H264, &["-c:a", "aac"]]),
    );
    let clip = opened(ClipRequest::new(file, 2.0, 4.0));
    for format in ClipFormat::ALL {
        let (saved, path) = saved_as(&folder, &clip, ClipWay::AsItIs, format);
        let input = ffmpeg_safe::input_file(&path).unwrap();
        let title = ffmpeg_safe::tag(&input.metadata(), c"title");
        assert_eq!(title.as_deref(), Some("A Film"), "{format:?}");
        // The time code of the file is not true for a part of it.
        let has_time_code = (input.streams())
            .any(|stream| ffmpeg_safe::codec_tag(&stream.parameters()).to_le_bytes() == *b"tmcd");
        assert!(!has_time_code, "{format:?}");
        assert!(ffmpeg_safe::tag(&input.metadata(), c"timecode").is_none());
        let sound = input.streams().best(media::Type::Audio).unwrap();
        let language = ffmpeg_safe::language(&sound.metadata());
        assert_eq!(language.as_deref(), Some("fra"), "{format:?}");
        let chapters: Vec<(f64, f64, String)> = (super::about(&input).chapters.into_iter())
            .map(|chapter| (chapter.from, chapter.to, chapter.title))
            .collect();
        assert_eq!(chapters.len(), 2, "{format:?}: {chapters:?}");
        assert_eq!(chapters[0], (0.0, 0.5, "Second".into()), "{format:?}");
        assert_eq!((chapters[1].0, &*chapters[1].2), (0.5, "Third"));
        assert!((chapters[1].1 - (saved.to - saved.from)).abs() < 0.2);
    }
}

#[test]
fn a_full_disk_is_said() {
    let folder = Folder::new("full");
    let file = video(&folder, "a.mp4");
    let clip = opened(ClipRequest::new(file, 0.0, 6.0));
    let mut ways = vec![ClipWay::AsItIs];
    if encodes_here(VideoCodec::H264, false) {
        ways.push(ClipWay::Exact);
    }
    for way in ways {
        for format in ClipFormat::ALL {
            for room in [0, 100, 20_000] {
                let disk = Disk {
                    written: Bytes::default(),
                    room,
                };
                let failed = clip.save(way, format, disk, |_| {}).unwrap_err();
                let full = io::Error::from_raw_os_error(libc::ENOSPC).to_string();
                let full = full.split(" (").next().unwrap();
                assert!(
                    failed.to_string().contains(full),
                    "{way:?} {format:?} with room for {room}: {failed}"
                );
            }
        }
    }
}

#[test]
fn saving_stops_when_it_is_told_to() {
    let folder = Folder::new("stopped");
    let file = video(&folder, "a.mp4");
    let mut ways = vec![ClipWay::AsItIs];
    if encodes_here(VideoCodec::H264, false) {
        ways.push(ClipWay::Exact);
    }
    for way in ways {
        let stop = Arc::new(AtomicBool::new(false));
        let clip = Clip::open(
            ClipRequest::new(file.clone(), 0.0, 6.0),
            Arc::clone(&stop),
            |_| {},
        )
        .unwrap();
        let format = clip.format(way).unwrap();
        let mut reached = Vec::new();
        let result = clip.save(way, format, Bytes::default(), |done| {
            reached.push(done);
            if done > 0.3 {
                stop.store(true, Ordering::Relaxed);
            }
        });
        assert!(matches!(result, Err(Error::Source(_))), "{way:?}");
        assert!(*reached.last().unwrap() < 0.6, "{way:?}: {reached:?}");
        // The file is not opened any more either.
        assert!(Clip::open(ClipRequest::new(file.clone(), 0.0, 6.0), stop, |_| {}).is_err());
    }
}

#[test]
fn progress_goes_from_none_to_all() {
    let folder = Folder::new("progress");
    let clip = opened(ClipRequest::new(video(&folder, "a.mp4"), 1.0, 5.0));
    let mut done = Vec::new();
    clip.save(ClipWay::AsItIs, ClipFormat::Mp4, Bytes::default(), |part| {
        done.push(part)
    })
    .unwrap();
    assert!(done.is_sorted(), "{done:?}");
    assert!(done[0] < 0.1 && *done.last().unwrap() > 0.9, "{done:?}");
}

#[test]
fn a_part_with_nothing_in_it_is_an_error() {
    let folder = Folder::new("nothing");
    let file = video(&folder, "a.mp4");
    for (from, to) in [(3.0, 3.0), (4.0, 3.0), (7.0, 9.0), (f64::NAN, 1.0)] {
        let clip = Clip::open(
            ClipRequest::new(file.clone(), from, to),
            Arc::default(),
            |_| {},
        );
        assert!(matches!(clip, Err(Error::Source(_))), "{from}–{to}");
    }
}

#[test]
fn what_is_not_media_is_an_error() {
    let folder = Folder::new("not-media");
    let srt = PathBuf::from(folder.written("s.srt", SRT));
    let text = PathBuf::from(folder.written("a.mp4", "not a video"));
    for file in [srt, text, folder.0.join("missing.mp4")] {
        let clip = Clip::open(
            ClipRequest::new(file.clone(), 0.0, 1.0),
            Arc::default(),
            |_| {},
        );
        assert!(matches!(clip, Err(Error::Source(_))), "{file:?}");
    }
}

/// A clip that a format cannot hold is not begun.
#[test]
fn a_format_without_room_for_the_video_is_refused() {
    let folder = Folder::new("refused");
    let prores = args(&[&PICTURE, &["-c:v", "prores_ks"]]);
    let clip = opened(ClipRequest::new(folder.made("a.mov", &prores), 1.0, 2.0));
    assert_eq!(clip.left_out(ClipWay::AsItIs, ClipFormat::Mp4), None);
    let bytes = Bytes::default();
    let saved = clip.save(ClipWay::AsItIs, ClipFormat::Mp4, bytes.clone(), |_| {});
    assert!(saved.is_err());
    assert!(bytes.0.lock().unwrap().get_ref().is_empty());
}

/// An exact clip of a video read as other colors has their label, whatever
/// the file's own is. A copy has the file's.
#[test]
fn an_exact_clip_has_the_colors_its_video_is_read_as() {
    use ::hdr::ColorFormat;
    if !(encodes_here(VideoCodec::H264, false) && encodes_here(VideoCodec::Hevc, true)) {
        return;
    }
    let folder = Folder::new("read-as");
    let label = |path: &Path| {
        let input = ffmpeg_safe::input_file(path).unwrap();
        let video = input.streams().best(media::Type::Video).unwrap();
        ffmpeg_safe::Colors::of_parameters(&video.parameters())
    };
    let sdr = video(&folder, "sdr.mp4");
    let hdr10 = folder.made("hdr10.mkv", &args(&[&PICTURE, &HDR10]));
    for (name, file) in [("SDR", sdr), ("HDR10", hdr10)] {
        let own = label(&file);
        for format in ColorFormat::ALL {
            let clip = opened(ClipRequest {
                adjustments: Some(Adjustments {
                    colors: Some(format),
                    ..Adjustments::default()
                }),
                ..ClipRequest::new(file.clone(), 1.0, 1.5)
            });
            let (_, exact) = saved(&folder, &clip, ClipWay::Exact);
            let (exact, want) = (label(&exact), format.colors(own, 360));
            assert_eq!(exact.primaries, want.primaries, "{name}, {format:?}");
            assert_eq!(exact.transfer, want.transfer, "{name}, {format:?}");
            let (_, copy) = saved(&folder, &clip, ClipWay::AsItIs);
            assert_eq!(label(&copy).transfer, own.transfer, "{name}, copied");
        }
    }
}
