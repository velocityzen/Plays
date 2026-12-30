//! Helpers for tests of the media engine. Other crates can use them with the
//! `testing` feature.
//!
//! - [`fixture`], [`sample`] and [`ignored`] return files that the tests play.
//! - [`made`] creates media with the `ffmpeg` tool.
//! - [`http`] and [`tcp`] serve files as network streams.
//! - [`held_open`] and [`held_cover`] make a file wait before it opens.

use std::path::{Path, PathBuf};
use std::sync::Arc;

pub mod episode;
pub mod http;
pub mod made;
pub mod tcp;

pub use stream_server::testing::ffmpeg;
pub use test_hooks::testing::{
    Ending, Gate, HoldingBack, Work, changed, changes, changes_here, holds_back, remove_after_test,
    test_folder, until, wait_for_change,
};

use crate::canvas::Canvas;
use crate::{Resources, external};
use made::{made_from, made_in, media, media_folder};

thread_local! {
    /// What `resources` returns on this thread.
    static RESOURCES: Resources = Resources::new();
}

/// Returns the shared values for the players of a test.
///
/// Each thread has its own, so that tests that run at the same time do not
/// share decoders and frames.
pub fn resources() -> Resources {
    RESOURCES.with(Clone::clone)
}

/// Returns the root folder of the repository.
pub fn root() -> PathBuf {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    crates.parent().unwrap().to_path_buf()
}

/// Returns the folder `tests/fixtures`, which contains small media files for
/// the tests.
pub fn fixtures() -> PathBuf {
    root().join("tests/fixtures")
}

/// Returns the path of a file in `tests/fixtures`.
pub fn fixture(name: &str) -> PathBuf {
    fixtures().join(name)
}

/// Returns a file in `ignore/subtitles`, which contains subtitle samples of
/// the FFmpeg project.
///
/// They are not part of the repository, and you can get them from
/// `fate-suite.ffmpeg.org/sub`. If the file is missing, the function reports
/// that the test is skipped, and returns `None`.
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

/// Returns a file in `ignore`, which contains large files and files that the
/// repository cannot include.
///
/// If the file is missing, the function reports that the test is skipped, and
/// returns `None`.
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

/// Returns `true` if the system reports a GPU that decodes H.264. Otherwise it
/// reports that the test is skipped.
pub fn gpu_decodes() -> bool {
    let devices = decoders::Devices::default();
    let says = devices.hardware_decodes(ffmpeg_next::codec::Id::H264);
    if !says {
        test_skipped::skip(
            test_skipped::Need::Gpu,
            "nothing here decodes H.264 on a GPU",
        );
    }
    says
}

/// Returns `true` if there is a GPU to draw and filter pictures with.
/// Otherwise it reports that the test is skipped.
pub fn gpu_draws() -> bool {
    match gpui::OffscreenRenderer::new() {
        Ok(_) => true,
        Err(err) => {
            test_skipped::skip(test_skipped::Need::Gpu, &format!("no GPU here ({err:#})"));
            false
        }
    }
}

/// Copies a part of an HLS stream of Apple to the folder of `test`, and
/// returns the path of its new playlist `defined.m3u8`.
///
/// `part` is the folder of the part in `ignore/hls/apple-bipbop-fmp4`: `a1`
/// for sound, or `s1/en` for English subtitles. In the new playlist, a
/// variable replaces the file name `file`. Plays can read such a playlist, and
/// FFmpeg cannot. If the stream is missing, the function reports that the test
/// is skipped, and returns `None`.
///
/// # Panics
///
/// Panics if the files cannot be copied.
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

/// Returns a video of four seconds with English sound and English PGS
/// subtitles, which are not the default track.
///
/// The subtitles are a box from second 1 to 2, and a forced box from second 3
/// to 4.
pub fn forced_media() -> PathBuf {
    forced_media_in(&media_folder())
}

/// Creates the same video as [`forced_media`] in `folder`.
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

/// Makes the subtitle file at `path` wait when it is opened, until you open
/// the returned gate. It simulates a slow disk or network share.
pub fn held_open(path: PathBuf) -> Arc<Gate> {
    let gate = Arc::new(Gate::default());
    (external::hooks::HELD.lock().unwrap()).push((path, gate.clone()));
    gate
}

/// Makes the player that opens the file at `path` wait before it does, until
/// you open the returned gate. It simulates a slow disk or network share.
pub fn held_media(path: PathBuf) -> Arc<Gate> {
    let gate = Arc::new(Gate::default());
    (crate::decoder::HELD_MEDIA.lock().unwrap()).push((path, gate.clone()));
    gate
}

/// Makes the cover file at `path` wait when it is opened, until you open the
/// returned gate. It simulates a slow disk or network share.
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

/// Returns a folder with a short video with sound, in three forms:
///
/// - `stream.ts` is an MPEG-TS file.
/// - `hls/vod.m3u8` is an HLS stream that ends.
/// - `hls/live.m3u8` is the same HLS stream without an end, as a live stream
///   has it.
///
/// # Panics
///
/// Panics if `ffmpeg` cannot create the files.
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

/// Returns a Matroska file with a title, two chapters, and one stream of each
/// kind:
///
/// - H.264 video in BT.709.
/// - FLAC sound in French with the title "Commentary".
/// - SubRip subtitles in English, marked as forced and for people with a
///   hearing impairment.
/// - A text file as an attachment.
///
/// A file with English subtitles is next to it.
pub fn everything() -> PathBuf {
    made_in(&media_folder(), "probe/everything.en.srt", CUES, |out| {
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

/// Creates an opaque canvas. `pixel` returns the color of each pixel from its
/// column and its row.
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
