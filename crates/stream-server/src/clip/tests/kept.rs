use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use ffmpeg::codec::Id;
use ffmpeg::format::context::Input;

use super::*;
use crate::VideoCodec;
use crate::clip::tests::{
    Folder, H264, PICTURE, TONE, args, frames, of_kind, opened, read, saved, video,
};
use crate::clip::{Clip, ClipWay, Saved};
use crate::testing::encodes_here;

/// What goes wrong with a stream, at a time in seconds.
#[derive(Clone, Copy, PartialEq)]
enum Trouble {
    None,
    /// Nothing before it is kept any more.
    Gone(f64),
    /// A piece of it does not come.
    Missing(f64),
    /// It ends there.
    Ends(f64),
}

/// A stream that is in a file.
struct Streamed {
    input: Input,
    trouble: Trouble,
    /// A track that no format of a clip can hold.
    odd: Option<StreamSetup>,
}

impl StreamPackets for Streamed {
    fn streams(&self) -> Vec<StreamSetup> {
        (self.input.streams())
            .map(|stream| StreamSetup::of(&stream))
            .chain(self.odd.clone())
            .collect()
    }

    fn video(&self) -> Option<usize> {
        let video = self.input.streams().best(media::Type::Video)?;
        Some(video.index())
    }

    fn seek(&mut self, early: f64, from: f64) -> Result<(), String> {
        let mut to = early;
        if let Trouble::Gone(before) = self.trouble {
            if from < before {
                return Err("it is gone".to_owned());
            }
            to = early.max(before);
        }
        let ts = (to * f64::from(ffmpeg::ffi::AV_TIME_BASE)) as i64;
        self.input.seek(ts, ..ts).map_err(|err| err.to_string())
    }

    fn read(&mut self) -> Result<Option<Packet>, String> {
        let Some((stream, packet)) = self.input.packets().next() else {
            return Ok(None);
        };
        let ts = packet.dts().or(packet.pts()).unwrap();
        let at = ts as f64 * f64::from(stream.time_base());
        match self.trouble {
            Trouble::Missing(from) if at >= from => Err("a piece is missing".to_owned()),
            Trouble::Ends(from) if at >= from => Ok(None),
            _ => Ok(Some(packet)),
        }
    }
}

/// The stream that is in the file at `path`, with `trouble`.
fn stream(folder: &Folder, path: &Path, trouble: Trouble) -> ClipStream {
    ClipStream::new(empty(folder), opens(path.to_owned(), trouble))
}

fn opens(
    path: PathBuf,
    trouble: Trouble,
) -> impl Fn(Stopped) -> Result<Box<dyn StreamPackets>, String> + Send + Sync {
    move |_| {
        let input = ffmpeg_safe::input_file(&path).map_err(|err| err.to_string())?;
        Ok(Box::new(Streamed {
            input,
            trouble,
            odd: None,
        }))
    }
}

/// Makes empty files that no folder lists.
fn empty(folder: &Folder) -> impl Fn() -> io::Result<File> + Send + Sync + use<> {
    let path = folder.0.join("kept");
    move || {
        let file = (File::options().read(true).write(true).create_new(true)).open(&path)?;
        std::fs::remove_file(&path)?;
        Ok(file)
    }
}

fn streamed(request: ClipRequest) -> Result<Clip, String> {
    Clip::open(request, Arc::default(), |_| {}).map_err(|err| err.to_string())
}

/// The ways to save a clip that this computer has.
fn ways() -> Vec<ClipWay> {
    let mut ways = vec![ClipWay::AsItIs];
    if encodes_here(VideoCodec::H264, false) {
        ways.push(ClipWay::Exact);
    }
    ways
}

/// A clip of the stream in `file` is the clip of `file` itself, as `change`
/// asks for it.
#[track_caller]
fn assert_same(
    folder: &Folder,
    file: &Path,
    (from, to): (f64, f64),
    change: impl Fn(ClipRequest) -> ClipRequest,
) {
    let start = ffmpeg_start(file);
    let whole = opened(change(ClipRequest::new(file.to_owned(), from, to)));
    let part = change(ClipRequest {
        start: Some(start),
        ..ClipRequest::new(stream(folder, file, Trouble::None), from, to)
    });
    let part = streamed(part).unwrap();
    assert_eq!(part.has_video(), whole.has_video());
    for way in ways() {
        if way == ClipWay::Exact && !whole.can_be_exact() {
            assert!(!part.can_be_exact());
            continue;
        }
        let (expected, path) = saved(folder, &whole, way);
        let (expected_tracks, shown) = (read(&path), pictures(&whole, &path));
        let (got, path) = saved(folder, &part, way);
        let near = |a: f64, b: f64| (a - b).abs() < 0.0021;
        assert!(
            near(got.from, expected.from) && near(got.to, expected.to),
            "{way:?}: {got:?}, not {expected:?}"
        );
        assert_eq!(got.left_out, expected.left_out);
        let tracks = read(&path);
        assert_eq!(tracks.len(), expected_tracks.len());
        for (track, expected) in tracks.iter().zip(&expected_tracks) {
            assert_eq!((track.kind, track.id), (expected.kind, expected.id));
            assert_eq!(track.packets.len(), expected.packets.len(), "{way:?}");
            for (got, expected) in track.packets.iter().zip(&expected.packets) {
                assert!(near(got.at, expected.at), "{} {}", got.at, expected.at);
                let copied = way == ClipWay::AsItIs || track.kind != media::Type::Video;
                assert!(!copied || got.data == expected.data, "at {}", got.at);
            }
        }
        assert_eq!(pictures(&part, &path), shown, "{way:?}");
    }
}

/// How many pictures the file at `path` shows, if `clip` has any.
fn pictures(clip: &Clip, path: &Path) -> usize {
    if clip.has_video() {
        frames(path).len()
    } else {
        0
    }
}

/// Where the timeline of `file` starts, as a player takes it.
fn ffmpeg_start(file: &Path) -> f64 {
    let (_, media) = crate::media::open(
        &Opener::default(),
        &Source::File(file.to_owned()),
        &Arc::default(),
    )
    .unwrap();
    media.start
}

#[test]
fn a_clip_of_a_stream_is_the_clip_of_its_file() {
    let folder = Folder::new("kept-same");
    // FFmpeg seeks in MPEG-TS to any packet, and in the others to a keyframe.
    for name in ["a.ts", "a.mp4", "a.mkv"] {
        let file = video(&folder, name);
        for part in [(3.5, 4.5), (0.0, 1.0), (5.0, 6.0)] {
            assert_same(&folder, &file, part, |request| request);
        }
    }
}

#[test]
fn tracks_that_play_later_or_earlier_come_as_well() {
    let folder = Folder::new("kept-delays");
    let cues = (0..6).map(|at| format!("{at}\n00:00:0{at},000 --> 00:00:0{at},900\n{at}\n\n"));
    let subtitles = folder.written("s.srt", &cues.collect::<String>());
    let inputs = args(&[
        &PICTURE,
        &TONE,
        &["-i", &subtitles],
        &H264,
        &["-c:a", "aac"],
    ]);
    let file = folder.made("a.mkv", &inputs);
    for (sound, text) in [(1.31, -2.0), (-1.31, 2.5)] {
        assert_same(&folder, &file, (3.0, 4.0), |request| ClipRequest {
            audio_delay: sound,
            subtitle_delay: text,
            ..request
        });
    }
}

#[test]
fn sound_alone_is_a_clip_too() {
    let folder = Folder::new("kept-sound");
    let file = folder.made("a.m4a", &args(&[&TONE, &["-c:a", "aac"]]));
    assert_same(&folder, &file, (2.5, 4.5), |request| request);
}

/// A live stream counts from where it was opened.
#[test]
fn a_part_can_be_before_position_0() {
    let folder = Folder::new("kept-before");
    let file = video(&folder, "a.mp4");
    let part = streamed(ClipRequest {
        start: Some(4.0),
        ..ClipRequest::new(stream(&folder, &file, Trouble::None), -1.5, 0.5)
    });
    let (Saved { from, to, .. }, path) = saved(&folder, &part.unwrap(), ClipWay::AsItIs);
    assert!((from + 2.0).abs() < 0.002, "{from}");
    assert!((0.5..0.7).contains(&to), "{to}");
    assert!(of_kind(&read(&path), media::Type::Video).packets[0].key);
}

#[test]
fn a_part_starts_with_what_the_stream_still_has() {
    let folder = Folder::new("kept-oldest");
    let file = video(&folder, "a.mp4");
    let clip = |trouble, from| {
        let stream = stream(&folder, &file, trouble);
        streamed(ClipRequest::new(stream, from, from + 1.0))
    };
    // From the keyframe at 2 seconds, which is not a second before the part.
    let part = clip(Trouble::Gone(2.0), 2.5).unwrap();
    assert!((part.starts(ClipWay::AsItIs) - 2.0).abs() < 0.002);
    assert_eq!(clip(Trouble::Gone(2.0), 1.5).err().unwrap(), "it is gone");
}

#[test]
fn a_stream_that_stops_in_the_part_gives_no_clip() {
    let folder = Folder::new("kept-stops");
    for name in ["a.ts", "a.mp4"] {
        let file = video(&folder, name);
        let start = ffmpeg_start(&file);
        let why = |trouble| {
            let stream = stream(&folder, &file, trouble);
            let request = ClipRequest::new(stream, 1.0, 5.0);
            streamed(ClipRequest {
                start: Some(start),
                ..request
            })
            .err()
        };
        assert_eq!(why(Trouble::Missing(4.0)).unwrap(), "a piece is missing");
        assert_eq!(
            why(Trouble::Ends(3.5)).unwrap(),
            "the stream stopped before the end of this part"
        );
        // What comes after the part is of no matter.
        assert_eq!(why(Trouble::Missing(start + 5.3)), None, "{name}");
    }
}

#[test]
fn a_stream_that_does_not_open_gives_no_clip() {
    let folder = Folder::new("kept-refused");
    let refused = ClipStream::new(empty(&folder), |_| Err("the link is over".to_owned()));
    let why = streamed(ClipRequest::new(refused, 1.0, 2.0)).err().unwrap();
    assert_eq!(why, "the link is over");
    let full = ClipStream::new(
        || Err(io::Error::from(io::ErrorKind::StorageFull)),
        opens(video(&folder, "a.mp4"), Trouble::None),
    );
    let why = Clip::open(ClipRequest::new(full, 1.0, 2.0), Arc::default(), |_| {});
    assert!(matches!(why.err(), Some(Error::Io(_))));
    // It is not even asked for a part with nothing in it.
    let asked = ClipStream::new(empty(&folder), |_| panic!("it was asked"));
    assert!(streamed(ClipRequest::new(asked, 2.0, 2.0)).is_err());
}

#[test]
fn it_says_how_much_of_the_part_came_until_it_is_stopped() {
    let folder = Folder::new("kept-progress");
    let file = video(&folder, "a.mp4");
    for stops_at in [0.5, 2.0] {
        let request = ClipRequest::new(stream(&folder, &file, Trouble::None), 1.0, 5.0);
        let (stop, mut came) = (Arc::new(AtomicBool::new(false)), Vec::new());
        let clip = Clip::open(request, Arc::clone(&stop), |part| {
            came.push(part);
            stop.store(part > stops_at, Ordering::Relaxed);
        });
        assert!(came.is_sorted() && came[0] < 0.1, "{came:?}");
        assert_eq!(clip.is_ok(), stops_at > 1.0);
        let last = *came.last().unwrap();
        assert!(
            if clip.is_ok() {
                last > 0.99
            } else {
                last < 0.6
            },
            "{last}"
        );
    }
}

#[test]
fn a_track_that_no_file_can_hold_is_counted() {
    let folder = Folder::new("kept-odd");
    let file = video(&folder, "a.mp4");
    let odd = ClipStream::new(empty(&folder), move |_| {
        let input = ffmpeg_safe::input_file(&file).map_err(|err| err.to_string())?;
        let mut odd = StreamSetup::of(&input.stream(1).unwrap());
        odd.index = 2;
        odd.parameters.set_medium(media::Type::Subtitle);
        odd.parameters.set_id(Id::DVB_TELETEXT);
        Ok(Box::new(Streamed {
            input,
            trouble: Trouble::None,
            odd: Some(odd),
        }))
    });
    let clip = streamed(ClipRequest::new(odd, 1.0, 2.0)).unwrap();
    assert_eq!(clip.left_out(ClipWay::AsItIs, ClipFormat::Mp4), Some(1));
    assert_eq!(saved(&folder, &clip, ClipWay::AsItIs).0.left_out, 1);
}
