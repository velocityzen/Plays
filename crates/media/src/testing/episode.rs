//! An episode put in `ignore/`, whose subtitles are fitted to its sound:
//! its English subtitles' lines, and the same lines timed otherwise.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::external;

pub const EPISODE: &str = "Neon Genesis Evangelion 01.mkv";
/// Its English subtitles.
const SUBTITLES: usize = 14;
pub const FRAME_RATE: f64 = 24000.0 / 1001.0;

/// The episode's English subtitles, each its start and end.
pub fn lines(episode: &Path) -> Vec<(f64, f64)> {
    let video = external::Video::default();
    let stop = AtomicBool::new(false);
    external::lines((episode, SUBTITLES), &video, 0.0, &stop).unwrap()
}

/// A subtitle file in a folder of `test`'s of `lines` with each time
/// `time` turns it to.
pub fn retimed(test: &str, lines: &[(f64, f64)], time: impl Fn(f64) -> f64) -> PathBuf {
    let stamp = |seconds: f64| {
        let millis = (seconds * 1000.0).round() as i64;
        let (hours, minutes) = (millis / 3_600_000, millis / 60_000 % 60);
        let (seconds, millis) = (millis / 1000 % 60, millis % 1000);
        format!("{hours:02}:{minutes:02}:{seconds:02},{millis:03}")
    };
    let mut srt = String::new();
    for (at, &(start, end)) in lines.iter().enumerate() {
        let (start, end) = (stamp(time(start)), stamp(time(end)));
        write!(srt, "{}\n{start} --> {end}\nLine {at}\n\n", at + 1).unwrap();
    }
    let folder = crate::testing::test_folder(test);
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("retimed.srt");
    fs::write(&path, srt).unwrap();
    path
}
