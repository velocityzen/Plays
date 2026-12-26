//! Helpers for tests of the media engine, and with the `testing` feature
//! for other crates' tests: the files they play (`fixture`, `ignored`,
//! `sample`), media made for them with the `ffmpeg` tool (`made`), served
//! over HTTP (`http`) or at `tcp://` (`tcp`), and what holds a subtitle
//! file shut (`held_open`).
//! What a test waits for is the test hooks' (`test_hooks::testing`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

pub mod episode;
pub mod http;
pub mod made;
pub mod tcp;

pub use stream_server::testing::ffmpeg;
pub use test_hooks::testing::{
    Ending, Gate, HoldingBack, Work, changed, changed_since, changes, changes_here,
    gone_as_test_ends, holds_back, test_folder, until,
};

use crate::canvas::Canvas;
use crate::external;
use made::{kept, made_from, made_in, media};

/// The repository's folder, where the files tests play are.
pub fn root() -> PathBuf {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    crates.parent().unwrap().to_path_buf()
}

/// `tests/fixtures`, the small media files the tests play.
pub fn fixtures() -> PathBuf {
    root().join("tests/fixtures")
}

/// A file in `tests/fixtures`.
pub fn fixture(name: &str) -> PathBuf {
    fixtures().join(name)
}

/// One of FFmpeg's samples of subtitles (`fate-suite.ffmpeg.org/sub`),
/// where it's been put in `ignore/subtitles`, as they're FFmpeg's to give
/// out; none, said so, where it hasn't.
pub fn sample(name: &str) -> Option<PathBuf> {
    let path = root().join("ignore/subtitles").join(name);
    let there = path.is_file();
    if !there {
        test_skipped::skip(
            test_skipped::Need::Assets,
            &format!("{name} isn't in ignore/subtitles"),
        );
    }
    there.then_some(path)
}

/// A file put in `ignore/`, as big or someone else's to give out, where
/// it has been; none, said so, where it hasn't.
pub fn ignored(name: &str) -> Option<PathBuf> {
    let path = root().join("ignore").join(name);
    let there = path.is_file();
    if !there {
        test_skipped::skip(
            test_skipped::Need::Assets,
            &format!("{name} isn't in ignore"),
        );
    }
    there.then_some(path)
}

/// Whether the system says a GPU here decodes H.264: where none does, as
/// where tests are told to do without one, said, the test going unchecked.
pub fn gpu_decodes() -> bool {
    let says = decoders::hardware_decodes(ffmpeg_next::codec::Id::H264);
    if !says {
        test_skipped::skip(
            test_skipped::Need::Gpu,
            "nothing here decodes H.264 on a GPU",
        );
    }
    says
}

/// Part `part` of Apple's HLS stream in `ignore/hls/apple-bipbop-fmp4`
/// (`a1`, 30 s of its sound, or `s1/en`, its English subtitles), copied
/// to the test's folder, with its playlist written again as
/// `defined.m3u8`: its files' names are given by a variable, for `file`
/// in them. FFmpeg's reader can't follow it, and Plays' can. None, said
/// so, where the stream isn't there.
pub fn defined_hls(test: &str, part: &str, file: &str) -> Option<PathBuf> {
    let playlist = ignored(&format!("hls/apple-bipbop-fmp4/{part}/prog_index.m3u8"))?;
    let folder = test_folder(test);
    std::fs::create_dir_all(&folder).unwrap();
    for entry in std::fs::read_dir(playlist.parent()?).unwrap() {
        let from = entry.unwrap().path();
        std::fs::copy(&from, folder.join(from.file_name()?)).unwrap();
    }
    let text = std::fs::read_to_string(&playlist).unwrap();
    let named = text.replace(file, "{$file}");
    let define = format!("#EXTM3U\n#EXT-X-DEFINE:NAME=\"file\",VALUE=\"{file}\"\n");
    let defined = folder.join("defined.m3u8");
    std::fs::write(&defined, named.replacen("#EXTM3U\n", &define, 1)).unwrap();
    Some(defined)
}

/// Four seconds of video, English sound, and English PGS, not the
/// default: a box from 1 to 2, then a forced one from 3 to 4.
pub fn forced_media() -> PathBuf {
    forced_media_in(&kept())
}

/// As `forced_media`, made in `folder`. Its picture file is written where
/// it's made, for it alone, and makes part of how it's made.
pub fn forced_media_in(folder: &Path) -> PathBuf {
    let shape = ((100, 400), (200, 20));
    let sets = [
        subtitles::testing::pgs_shown((720, 480), shape, false, (1.0, 2.0)),
        subtitles::testing::pgs_shown((720, 480), shape, true, (3.0, 4.0)),
    ];
    made::made_from_in(
        folder,
        "ffmpeg",
        "forced.mkv",
        &[("boxes.sup", sets.concat())],
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=160x120:rate=25:duration=4",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=4",
            // At its own times, not moved to start at 0.
            "-itsoffset",
            "1",
            "-i",
            "boxes.sup",
            "-map",
            "0",
            "-map",
            "1",
            "-map",
            "2",
            "-c:v",
            "libx264",
            "-g",
            "25",
            "-c:a",
            "aac",
            "-c:s",
            "copy",
            "-metadata:s:a:0",
            "language=eng",
            "-metadata:s:s:0",
            "language=eng",
            "-disposition:s:0",
            "0",
            "-f",
            "matroska",
        ],
    )
}

/// Have the subtitle file at `path` wait to open till the gate given is
/// opened, as on a share slow to answer.
pub fn held_open(path: PathBuf) -> Arc<Gate> {
    let gate = Arc::new(Gate::default());
    (external::hooks::HELD.lock().unwrap()).push((path, gate.clone()));
    gate
}

/// Have the cover file at `path` wait to open till the gate given is
/// opened, as `held_open` has a subtitle file wait.
pub fn held_cover(path: PathBuf) -> Arc<Gate> {
    let gate = Arc::new(Gate::default());
    (crate::decoder::HELD_COVERS.lock().unwrap()).push((path, gate.clone()));
    gate
}

/// How `stream_media` makes its video.
const STREAM: &[&str] = &[
    "-f",
    "lavfi",
    "-i",
    "testsrc=size=320x240:rate=25:duration=4",
    "-f",
    "lavfi",
    "-i",
    "sine=frequency=440:sample_rate=48000:duration=4",
    "-c:v",
    "libx264",
    "-preset",
    "ultrafast",
    "-g",
    "25",
    "-pix_fmt",
    "yuv420p",
    "-c:a",
    "aac",
    "-ac",
    "2",
];

/// How `stream_media` makes the HLS version of its video.
const HLS: &[&str] = &[
    "-c",
    "copy",
    "-f",
    "hls",
    "-hls_time",
    "1",
    "-hls_list_size",
    "0",
    "-hls_playlist_type",
    "vod",
];

/// A short video with sound, as MPEG-TS, plus an HLS version of it in `hls/`.
pub fn stream_media() -> PathBuf {
    let ts = media("stream.ts", STREAM);
    let dir = ts.parent().unwrap().to_path_buf();
    made_in(&dir, "hls", &format!("{STREAM:?} {HLS:?}"), |hls| {
        std::fs::create_dir(hls).map_err(|err| err.to_string())?;
        let status = crate::testing::ffmpeg()
            .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
            .arg(&ts)
            .args(HLS)
            .arg("-hls_segment_filename")
            .arg(hls.join("segment%d.ts"))
            .arg(hls.join("vod.m3u8"))
            .status()
            .map_err(|err| err.to_string())?;
        if !status.success() {
            return Err("ffmpeg couldn't make the HLS version".into());
        }
        // The same segments without an end: what a live stream looks like.
        let vod = std::fs::read_to_string(hls.join("vod.m3u8")).map_err(|err| err.to_string())?;
        let live: String = vod
            .lines()
            .filter(|l| !l.starts_with("#EXT-X-ENDLIST") && !l.starts_with("#EXT-X-PLAYLIST-TYPE"))
            .map(|l| format!("{l}\n"))
            .collect();
        std::fs::write(hls.join("live.m3u8"), live).map_err(|err| err.to_string())
    });
    dir
}

const CUES: &str = "1\n00:00:00,000 --> 00:00:01,000\nHello\n";

const CHAPTERS: &str = ";FFMETADATA1\ntitle=Probed\n\
    [CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=1000\ntitle=One\n\
    [CHAPTER]\nTIMEBASE=1/1000\nSTART=1000\nEND=2000\ntitle=Two\n";

/// A Matroska file of each kind of stream, titled and in two chapters:
/// H.264 in BT.709, FLAC in French titled "Commentary", SubRip in English
/// and forced, and a text file kept in it; with English subtitles beside
/// it.
pub fn everything() -> PathBuf {
    made_in(&kept(), "probe/everything.en.srt", CUES, |out| {
        std::fs::write(out, CUES).map_err(|err| err.to_string())
    });
    made_from(
        "ffmpeg",
        "probe/everything.mkv",
        &[
            ("cues.srt", CUES),
            ("chapters.txt", CHAPTERS),
            ("notes.txt", "Notes"),
        ],
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=320x240:rate=25:duration=2",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=2",
            "-i",
            "cues.srt",
            "-i",
            "chapters.txt",
            "-map",
            "0",
            "-map",
            "1",
            "-map",
            "2",
            "-map_metadata",
            "3",
            "-map_chapters",
            "3",
            "-attach",
            "notes.txt",
            "-metadata:s:3",
            "mimetype=text/plain",
            "-vf",
            "setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709:range=tv",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "flac",
            "-ac",
            "2",
            "-c:s",
            "srt",
            "-metadata:s:a:0",
            "language=fre",
            "-metadata:s:a:0",
            "title=Commentary",
            "-metadata:s:s:0",
            "language=eng",
            "-disposition:s:0",
            "forced+hearing_impaired",
        ],
    )
}

/// A canvas `width` × `height`, opaque, its pixels as `pixel` says.
pub fn canvas(width: usize, height: usize, pixel: impl Fn(usize, usize) -> [u16; 3]) -> Canvas {
    Canvas {
        width,
        height,
        pixels: (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .map(|(x, y)| pixel(x, y))
            .collect(),
        alpha: None,
        hdr: None,
    }
}
