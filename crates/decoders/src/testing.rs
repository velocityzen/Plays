//! Media and helpers for the tests of this crate.
//!
//! The tests create their media with the program `ffmpeg`, and keep the files
//! in the folder `decoders-tests` of the temporary folder. A file is created
//! again only if its recipe or the version of `ffmpeg` changes. This is safe
//! for tests that run at the same time.

use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use ffmpeg::{Packet, Rational, codec, frame};
use ffmpeg_next as ffmpeg;

use crate::pool::{self, Policy, Pool};
use crate::{Decoder, Hardware, Setup, Threads};

/// Returns the path of a fixture that all tests of the workspace share.
pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

/// Returns the path of a file in the folder `ignore`, which contains files
/// that are too large or not free to share.
///
/// If the file does not exist, the function reports a skipped test and returns
/// `None`.
pub fn ignored(name: &str) -> Option<PathBuf> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../ignore")
        .join(name);
    let there = path.is_file();
    if !there {
        test_skipped::skip(
            test_skipped::Need::Assets,
            &format!("{name} isn't in ignore"),
        );
    }
    there.then_some(path)
}

/// A real file in the folder `ignore` for each kind of ProRes. Use [`ignored`]
/// to find it.
pub const PRORES: [(&str, crate::ProRes); 7] = [
    (
        "prores/Sequence_1-Apple_ProRes_422_Proxy.mov",
        crate::ProRes::Proxy,
    ),
    (
        "prores/Sequence_1-Apple_ProRes_422_LT.mov",
        crate::ProRes::Lt,
    ),
    (
        "prores/Sequence_1-Apple_ProRes_422.mov",
        crate::ProRes::Standard,
    ),
    (
        "prores/Sequence_1-Apple_ProRes_422_HQ.mov",
        crate::ProRes::Hq,
    ),
    (
        "prores/prores4444_with_transparency.mov",
        crate::ProRes::P4444,
    ),
    ("prores/M001C007_161207_R00H.mov", crate::ProRes::Xq),
    (
        "prores/Filmplusgear-ProRes-RAW-testfiles-6.mov",
        crate::ProRes::Raw,
    ),
];

/// Creates a separate pool with a policy.
pub fn pool(policy: Policy) -> &'static Pool {
    Box::leak(Box::new(Pool::new(policy)))
}

/// Returns the settings for a stream, with one thread and 25 frames per
/// second.
///
/// With one thread, each frame comes out directly after its packet, except
/// frames that are shown after later ones.
pub fn setup(parameters: &codec::Parameters, time_base: Rational) -> Setup {
    Setup {
        time_base,
        frame_rate: 25.0,
        threads: Threads::of(parameters, 1),
        set_up: |_| {},
    }
}

/// Returns a decoder for an AV1 stream that claims to use a GPU but has none,
/// so that it fails.
///
/// `only` is the value of [`Hardware::only`].
pub fn without_its_gpu(parameters: &codec::Parameters, time_base: Rational, only: bool) -> Decoder {
    let pool = pool(Policy::NONE);
    let setup = setup(parameters, time_base);
    let mut decoder = Decoder::open(pool, parameters, false, setup).unwrap();
    let context = codec::context::Context::from_parameters(parameters.clone()).unwrap();
    let own = ffmpeg::decoder::find_by_name("av1").unwrap();
    let opened = context.decoder().open_as(own).unwrap().video().unwrap();
    let hardware = Hardware {
        api: "VideoToolbox",
        only,
    };
    decoder.pretend_on(
        pool.register(opened, pool::Key::new(parameters, 1), None),
        hardware,
    );
    decoder
}

/// Decodes packets and returns the frames in main memory. `end` is whether the
/// stream ends after the packets.
pub fn decoded(decoder: &mut Decoder, packets: &[Packet], end: bool) -> Vec<frame::Video> {
    let mut frames = Vec::new();
    let mut frame = frame::Video::empty();
    let mut take = |decoder: &mut Decoder| {
        while decoder.receive_in_memory(&mut frame) {
            frames.push(std::mem::replace(&mut frame, frame::Video::empty()));
        }
    };
    for packet in packets {
        decoder.send(packet);
        take(decoder);
    }
    if end {
        decoder.send_eof();
        take(decoder);
    }
    frames
}

/// Returns `true` if the GPU refused the stream or failed. In that case, the
/// function reports that the test was skipped.
pub fn refused(decoder: &Decoder) -> bool {
    test_skipped::gpu_refused(decoder.refused())
}

/// Returns a packet with the times of `packet` and content that no decoder can
/// read.
pub fn garbled(packet: &Packet) -> Packet {
    let mut garbled = Packet::copy(&[0xff; 64]);
    garbled.set_pts(packet.pts());
    garbled.set_dts(packet.dts());
    garbled
}

/// Returns two seconds of H.264 video with 160×120 pixels and 25 frames per
/// second.
pub fn clip() -> PathBuf {
    h264("clip-h264.mp4", "160x120")
}

/// Returns two seconds of H.264 video with 320×240 pixels and 25 frames per
/// second.
pub fn bigger_clip() -> PathBuf {
    h264("clip-bigger-h264.mp4", "320x240")
}

/// Returns four seconds of H.264 video with open GOPs, 160×120 pixels and 25
/// frames per second.
///
/// There is one keyframe per second. The first one is an IDR picture. The
/// others are I-frames, and pictures after them can refer to pictures before
/// them.
pub fn open_gop_clip() -> PathBuf {
    media(
        "clip-open-gop-h264.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=160x120:rate=25:duration=4",
            "-c:v",
            "libx264",
            "-x264-params",
            "open-gop=1:keyint=25:min-keyint=25:scenecut=0",
            "-bf",
            "2",
            "-pix_fmt",
            "yuv420p",
        ],
    )
}

/// Returns two seconds of Motion JPEG video with 160×120 pixels. No GPU
/// decodes it in these tests.
pub fn mjpeg_clip() -> PathBuf {
    media(
        "clip-mjpeg.mkv",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=160x120:rate=25:duration=2",
            "-c:v",
            "mjpeg",
            "-pix_fmt",
            "yuvj420p",
        ],
    )
}

/// Returns two seconds of ProRes 422 video with 160×120 pixels. Each frame can
/// be decoded alone.
pub fn prores_clip() -> PathBuf {
    media(
        "clip-prores.mov",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=160x120:rate=25:duration=2",
            "-c:v",
            "prores_ks",
            "-pix_fmt",
            "yuv422p10le",
        ],
    )
}

/// Returns two seconds of AV1 video with 320×240 pixels, 25 frames per second
/// and one keyframe per second.
pub fn av1_clip() -> PathBuf {
    media(
        "clip-av1.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x240:rate=25:duration=2",
            "-c:v",
            "libsvtav1",
            "-g",
            "25",
            "-pix_fmt",
            "yuv420p",
        ],
    )
}

/// Returns two seconds of VP9 video with 320×240 pixels, 25 frames per second
/// and one keyframe per second.
pub fn vp9_clip() -> PathBuf {
    media(
        "clip-vp9.webm",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x240:rate=25:duration=2",
            "-c:v",
            "libvpx-vp9",
            "-deadline",
            "realtime",
            "-cpu-used",
            "8",
            "-g",
            "25",
            "-pix_fmt",
            "yuv420p",
        ],
    )
}

/// Returns the parameters, the time base and all packets of the video stream
/// in a file.
pub fn packets(path: &Path) -> (codec::Parameters, ffmpeg::Rational, Vec<ffmpeg::Packet>) {
    let mut input = ffmpeg_safe::input_file(path).unwrap();
    let stream = input.streams().best(ffmpeg::media::Type::Video).unwrap();
    let (index, parameters, time_base) = (
        stream.index(),
        stream.parameters().clone(),
        stream.time_base(),
    );
    let packets = (input.packets())
        .filter(|(stream, _)| stream.index() == index)
        .map(|(_, packet)| packet)
        .collect();
    (parameters, time_base, packets)
}

fn h264(name: &str, size: &str) -> PathBuf {
    let source = format!("testsrc2=size={size}:rate=25:duration=2");
    media(
        name,
        &[
            "-f", "lavfi", "-i", &source, "-c:v", "libx264", "-pix_fmt", "yuv420p",
        ],
    )
}

/// Returns the parameters of the video stream in a file.
pub fn parameters(path: &Path) -> codec::Parameters {
    let input = ffmpeg_safe::input_file(path).unwrap();
    let stream = input.streams().best(ffmpeg::media::Type::Video).unwrap();
    stream.parameters().clone()
}

/// Returns the first line of the output of `ffmpeg -version`. It is empty if
/// the program does not run.
pub fn ffmpeg_version() -> &'static str {
    static SAID: OnceLock<String> = OnceLock::new();
    SAID.get_or_init(|| {
        let output = Command::new("ffmpeg").arg("-version").output();
        output
            .ok()
            .and_then(|output| {
                let text = String::from_utf8_lossy(&output.stdout);
                text.lines().next().map(str::to_owned)
            })
            .unwrap_or_default()
    })
}

/// Creates the file `name` with `ffmpeg` and the arguments `args`, and returns
/// its path.
///
/// The name of the output file is added after `args`. If the file already
/// exists with the same arguments and version of `ffmpeg`, it is not created
/// again. The function writes this information to a file with the extension
/// `made`.
///
/// # Panics
///
/// Panics if `ffmpeg` is not installed or cannot create the file.
pub fn media(name: &str, args: &[&str]) -> PathBuf {
    ffmpeg::init().unwrap();
    let folder = std::env::temp_dir().join("decoders-tests");
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    let recipe = format!("{}: {args:?}", ffmpeg_version());
    let mut how = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_added_extension("made"))
        .unwrap();
    how.lock().unwrap();
    let mut was = String::new();
    how.read_to_string(&mut was).unwrap();
    if was == recipe && path.exists() {
        return path;
    }
    // Made under a name of its own, then put in place whole.
    static MADE: AtomicUsize = AtomicUsize::new(0);
    let making = folder.join(format!(
        ".making-{}-{}-{name}",
        std::process::id(),
        MADE.fetch_add(1, Ordering::Relaxed)
    ));
    let output = Command::new("ffmpeg")
        .args(["-nostdin", "-hide_banner", "-loglevel", "error", "-y"])
        .args(args)
        .arg(&making)
        .output()
        .unwrap_or_else(|err| {
            panic!("`ffmpeg` isn't installed ({err}), and the tests make their media with it")
        });
    assert!(
        output.status.success(),
        "`ffmpeg` couldn't make {name}: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    fs::rename(&making, &path).unwrap();
    how.set_len(0).unwrap();
    how.rewind().unwrap();
    how.write_all(recipe.as_bytes()).unwrap();
    path
}

#[cfg(test)]
#[path = "tests/testing.rs"]
mod tests;
