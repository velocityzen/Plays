//! Media the tests make with the `ffmpeg` tool: kept in `decoders-tests`
//! in the temporary folder, made once, and again only when made another
//! way. Tests run at once, and so do test runs, so each is made whole
//! before it's where they look.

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

/// The fixture `name`, which the workspace's tests share.
pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

/// A file put in `ignore/`, as big or someone else's to give out, where it
/// has been; none, said so, where it hasn't.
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

/// A real file of each kind of ProRes, in `ignore/` (`ignored`).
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

/// A pool of its own doing as `policy` says, apart from others'.
pub fn pool(policy: Policy) -> &'static Pool {
    Box::leak(Box::new(Pool::new(policy)))
}

/// How the stream of `parameters` is decoded, its packets' times in
/// `time_base`: on a thread, so that each packet's frame comes out as it's
/// decoded, but for those that show after the frames that follow them.
pub fn setup(parameters: &codec::Parameters, time_base: Rational) -> Setup {
    Setup {
        time_base,
        frame_rate: 25.0,
        threads: Threads::of(parameters, 1),
        set_up: |_| {},
    }
}

/// A decoder of the AV1 stream of `parameters`, its packets' times in
/// `time_base`, said to be on a GPU it doesn't have, decoding `only` there
/// or not: FFmpeg's own AV1 decoder, given none.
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
        pool.opened(opened, pool::Key::new(parameters, 1), None),
        hardware,
    );
    decoder
}

/// The frames `decoder` gives of `packets` in memory, the stream ending
/// after them where `end`.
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

/// Whether the GPU declined `decoder` or failed on it, a stream it decodes
/// at other times: said, the test going unchecked. A VM's VideoToolbox,
/// as GitHub's macOS runner has it, refuses a session now and then.
pub fn refused(decoder: &Decoder) -> bool {
    let refused = decoder.refused();
    if refused {
        test_skipped::skip(
            test_skipped::Need::Gpu,
            "the GPU here refused a stream it decodes at other times",
        );
    }
    refused
}

/// A packet in `packet`'s place that no decoder can read.
pub fn garbled(packet: &Packet) -> Packet {
    let mut garbled = Packet::copy(&[0xff; 64]);
    garbled.set_pts(packet.pts());
    garbled.set_dts(packet.dts());
    garbled
}

/// Two seconds of H.264 at 160×120, 25 frames a second.
pub fn clip() -> PathBuf {
    h264("clip-h264.mp4", "160x120")
}

/// As `clip`, at 320×240.
pub fn bigger_clip() -> PathBuf {
    h264("clip-bigger-h264.mp4", "320x240")
}

/// Four seconds of H.264 at 160×120, 25 frames a second, a keyframe a
/// second: the first an IDR, the rest I-frames of open GOPs, which pictures
/// before them are referred to past.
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

/// Two seconds of Motion JPEG at 160×120, which no GPU here decodes.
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

/// Two seconds of ProRes 422 at 160×120, whose frames stand alone.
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

/// Two seconds of AV1 at 320×240, 25 frames a second, a keyframe a second.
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

/// Two seconds of VP9 at 320×240, 25 frames a second, a keyframe a second.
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

/// The video stream of the file at `path`: its parameters, time base and
/// packets.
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

/// The parameters of the video stream of the file at `path`.
pub fn parameters(path: &Path) -> codec::Parameters {
    let input = ffmpeg_safe::input_file(path).unwrap();
    let stream = input.streams().best(ffmpeg::media::Type::Video).unwrap();
    stream.parameters().clone()
}

/// The first line `ffmpeg -version` says, as `ffmpeg version 8.0 …`, asked
/// once a run: none where it says none, or can't be run.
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

/// `name`, which `ffmpeg` makes with `args`, the file named last. The test
/// fails if it can't be made. One test makes it while the others wait;
/// `name.made` beside it says how, and by which version of `ffmpeg`: made
/// by another, as after an upgrade, it's made again.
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
