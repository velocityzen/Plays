use std::fs::File;
use std::io::{self, Read as _};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use super::*;
use crate::clock::Time;
use crate::decoder::fetch::Fetched;
use crate::decoder::ladder::{Version, data_url};
use crate::decoder::segments::{Ffmpeg, Link, Network, stopped};
use crate::testing::stream_media;

/// What reads playlists, through FFmpeg, on a time the test steps.
fn fetching() -> Fetching {
    ffmpeg::init().unwrap();
    Fetching {
        network: Arc::new(Ffmpeg::default()),
        time: Time::stepped(Instant::now()),
        ahead: Arc::new(|| 0.0),
        stop: Arc::new(|| false),
        wait: Arc::new(|_| {}),
        held: HELD,
        downloads: None,
        name: "test".to_owned(),
        missed: OnceLock::new(),
    }
}

/// A playlist of two segments of 6 s, the first numbered `sequence`,
/// ended if `ended`.
fn listing(sequence: u64, ended: bool) -> String {
    lasting(sequence, &[6.0, 6.0], ended)
}

/// A playlist whose segments, the first numbered `sequence`, last
/// `lengths`, ended if `ended`.
fn lasting(sequence: u64, lengths: &[f64], ended: bool) -> String {
    let mut text = format!("#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXT-X-MEDIA-SEQUENCE:{sequence}\n");
    for (number, seconds) in (sequence..).zip(lengths) {
        text += &format!("#EXTINF:{seconds},\nhttp://example.test/{number}.ts\n");
    }
    if ended {
        text += "#EXT-X-ENDLIST\n";
    }
    text
}

#[test]
fn a_version_s_playlist_that_ends_is_read_once() {
    let fetching = fetching();
    let mut playlists = Playlists::default();
    let url = data_url(&listing(0, true));
    let read = playlists.get(&fetching, &url, None).unwrap();
    let starts: Vec<f64> = read.segments.iter().map(|segment| segment.start).collect();
    assert_eq!(starts, [0.0, 6.0], "on its own timeline");
    fetching.time.step(Duration::from_secs(3600));
    let again = playlists
        .get(&fetching, &url, Some(Duration::ZERO))
        .unwrap();
    assert!(Arc::ptr_eq(&read, &again), "kept");
}

#[test]
fn a_live_playlist_is_read_again_once_as_old_as_its_last_segment_is_long() {
    let fetching = fetching();
    let mut playlists = Playlists::default();
    let url = data_url(&listing(0, false));
    let read = playlists.get(&fetching, &url, None).unwrap();
    let at = playlists.read_at(&url).unwrap();
    fetching.time.step(Duration::from_millis(5900));
    let kept = playlists.get(&fetching, &url, None).unwrap();
    assert!(Arc::ptr_eq(&read, &kept), "younger than 6 s: kept");
    assert!(
        !Arc::ptr_eq(
            &read,
            &playlists
                .get(&fetching, &url, Some(Duration::from_secs(5)))
                .unwrap()
        ),
        "older than asked for: read again"
    );
    fetching.time.step(Duration::from_millis(100));
    let again = playlists.get(&fetching, &url, None).unwrap();
    assert!(!Arc::ptr_eq(&kept, &again), "read again");
    assert_eq!(*again, *read, "on the same timeline");
    assert!(playlists.read_at(&url).unwrap() > at);
}

#[test]
fn another_live_playlist_is_placed_by_the_one_read_last() {
    let fetching = fetching();
    let mut playlists = Playlists::default();
    playlists
        .get(&fetching, &data_url(&listing(4, false)), None)
        .unwrap();
    let other = playlists
        .get(&fetching, &data_url(&listing(5, false)), None)
        .unwrap();
    let starts: Vec<f64> = other.segments.iter().map(|segment| segment.start).collect();
    assert_eq!(
        starts,
        [6.0, 12.0],
        "5 starts where it did in the one before"
    );
    let ended = playlists
        .get(&fetching, &data_url(&listing(6, true)), None)
        .unwrap();
    assert_eq!(
        ended.segments[0].start, 12.0,
        "by the one read last: as the stream ends, it keeps its timeline"
    );
    let after = playlists
        .get(&fetching, &data_url(&listing(7, true)), None)
        .unwrap();
    assert_eq!(after.segments[0].start, 18.0, "after it ended too");
}

#[test]
fn a_playlist_read_first_after_the_stream_ended_is_placed_by_the_one_that_ended() {
    let fetching = fetching();
    let mut playlists = Playlists::default();
    let mut get = |text: String| playlists.get(&fetching, &data_url(&text), None).unwrap();
    get(lasting(4, &[6.0, 6.0], false));
    let ended = get(lasting(5, &[6.0, 2.0], true));
    let starts: Vec<f64> = ended.segments.iter().map(|segment| segment.start).collect();
    assert_eq!(starts, [6.0, 12.0], "5 starts where it did");
    let after = get(lasting(7, &[6.0], true));
    assert_eq!(
        after.segments[0].start, 14.0,
        "after the 2 s of the last one, which ended"
    );
}

#[test]
fn an_empty_or_unreadable_playlist_is_not_switched_to() {
    let fetching = fetching();
    let mut playlists = Playlists::default();
    let empty = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXT-X-ENDLIST\n";
    for (text, says) in [
        (empty.to_owned(), "lists no segments"),
        ("not a playlist".to_owned(), "isn't read"),
    ] {
        let err = playlists
            .get(&fetching, &data_url(&text), None)
            .unwrap_err();
        assert!(format!("{err:#}").contains(says), "{err:#}");
    }
    assert!(
        playlists.read.is_empty() && playlists.last.is_none(),
        "none kept"
    );
}

#[test]
fn the_timeline_starts_where_picture_or_sound_starts_first() {
    use media::Type::{Audio, Data, Subtitle, Video};
    let starts = [
        (Video, Some(10.0)),
        (Audio, Some(9.5)),
        (Subtitle, Some(2.0)),
        (Data, Some(1.0)),
    ];
    assert_eq!(first_start(starts.into_iter()), 9.5);
    assert_eq!(
        first_start([(Video, None), (Audio, Some(3.0))].into_iter()),
        3.0
    );
    assert_eq!(
        first_start([(Subtitle, Some(2.0))].into_iter()),
        0.0,
        "none says"
    );
    assert_eq!(first_start(std::iter::empty()), 0.0);
}

/// Where the versions of `Folder` are.
const FOLDER: &str = "http://folder.test/";

/// The bitrates of the versions of `Folder`, `light`, `middle` and `heavy`.
const VERSIONS: [(&str, u64); 3] = [
    ("light", 100_000),
    ("middle", 300_000),
    ("heavy", 2_000_000),
];

/// How fast what is asked for comes, in bits a second: nothing if it isn't
/// there.
type Comes = Box<dyn Fn(&str) -> Option<f64> + Send + Sync>;

/// A network that has the HLS stream of `stream_media`, four segments of 1 s,
/// as each of `VERSIONS`. What it is asked for comes as `comes` says, by its
/// version and name, on a time that it steps.
struct Folder {
    hls: PathBuf,
    time: Time,
    comes: Comes,
    /// The segments it was asked for.
    asked: Mutex<Vec<String>>,
}

impl Network for Folder {
    fn connect(
        &self,
        url: &str,
        _: &[(String, String)],
        _: &dyn Fn() -> bool,
    ) -> io::Result<Box<dyn Link>> {
        let asked = url.strip_prefix(FOLDER).ok_or(io::ErrorKind::NotFound)?;
        self.asked.lock().push(asked.to_owned());
        let rate = (self.comes)(asked).ok_or(io::ErrorKind::NotFound)?;
        let name = asked.split_once('/').map_or(asked, |(_, name)| name);
        Ok(Box::new(Slowly {
            file: File::open(self.hls.join(name))?,
            time: self.time.clone(),
            rate,
        }))
    }

    fn fetch(&self, url: &str, _: usize, _: &dyn Fn() -> bool) -> anyhow::Result<Option<Fetched>> {
        let asked = url.strip_prefix(FOLDER).context("elsewhere")?;
        (self.comes)(asked).context("gone")?;
        Ok(Some(Fetched {
            body: std::fs::read(self.hls.join("vod.m3u8"))?,
            location: url.to_owned(),
        }))
    }
}

/// A segment of `Folder`, which comes at `rate` bits a second.
struct Slowly {
    file: File,
    time: Time,
    rate: f64,
}

impl Link for Slowly {
    fn read(&mut self, buffer: &mut [u8], stop: &dyn Fn() -> bool) -> io::Result<usize> {
        if stop() {
            return Err(stopped());
        }
        let most = buffer.len().min(4096);
        let read = self.file.read(&mut buffer[..most])?;
        let seconds = read as f64 * 8.0 / self.rate;
        self.time.step(Duration::from_secs_f64(seconds));
        Ok(read)
    }

    fn size(&self) -> Option<u64> {
        self.file.metadata().ok().map(|file| file.len())
    }
}

/// The stream of `Folder`, as it plays.
struct Playing {
    network: Arc<Folder>,
    stop: Arc<AtomicBool>,
    opened: Result<Versions>,
}

impl Playing {
    /// The stream from version `start` on, 8 s read ahead all along. `comes`
    /// is given what says to stop, too.
    fn new(
        start: usize,
        comes: impl Fn(&str, &AtomicBool) -> Option<f64> + Send + Sync + 'static,
    ) -> Self {
        ffmpeg::init().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let (stops, told) = (Arc::clone(&stop), Arc::clone(&stop));
        let time = Time::stepped(Instant::now());
        let network = Arc::new(Folder {
            hls: stream_media().join("hls"),
            time: time.clone(),
            comes: Box::new(move |asked| comes(asked, &told)),
            asked: Mutex::new(Vec::new()),
        });
        let fetching = Arc::new(Fetching {
            network: Arc::clone(&network) as Arc<dyn Network>,
            time,
            ahead: Arc::new(|| 8.0),
            stop: Arc::new(move || stops.load(Ordering::SeqCst)),
            ..fetching()
        });
        let versions = VERSIONS.map(|(name, bandwidth)| {
            let playlist = format!("{FOLDER}{name}/vod.m3u8");
            let master = format!("#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH={bandwidth}\n{playlist}\n");
            Version {
                bandwidth,
                short_side: None,
                playlist,
                master: data_url(&master),
            }
        });
        let ladder = Ladder {
            versions: versions.into(),
            start,
            renditions: Vec::new(),
            variables: hls::Variables::default(),
            asks: None,
            reach: Reach::Network,
        };
        let bitrates = VERSIONS.map(|(_, bandwidth)| bandwidth).to_vec();
        let control = Control::new(bitrates, start).unwrap();
        let opened = Switching::open_with(fetching, control, ladder, None, false);
        Self {
            network,
            stop,
            opened: opened.map(Versions::new),
        }
    }

    /// What plays.
    fn feed(&mut self) -> &mut Versions {
        self.opened.as_mut().expect("it opens")
    }

    /// Read on till it ends or fails: the stream and time of each packet, and
    /// the error.
    fn read_on(&mut self) -> (Vec<(usize, Option<i64>)>, ffmpeg::Error) {
        let feed = self.feed();
        let mut read = Vec::new();
        loop {
            match feed.read() {
                Ok(packet) => read.push((packet.stream(), packet.dts())),
                Err(err) => return (read, err),
            }
        }
    }

    /// The segments asked for, in order.
    fn asked(&self) -> Vec<String> {
        self.network.asked.lock().clone()
    }

    /// The version it reads, and whether it switches no more.
    fn reads(&mut self) -> (&'static str, bool) {
        let server = self.feed().input.server();
        (VERSIONS[server.reading.version].0, server.control.fixed)
    }
}

/// All packets of the stream of `Folder`, read in one version.
fn all_packets() -> Vec<(usize, Option<i64>)> {
    let (read, err) = Playing::new(2, |_, _| Some(100e6)).read_on();
    assert_eq!(err, ffmpeg::Error::Eof);
    assert!(read.len() > 200, "4 s of picture and sound: {}", read.len());
    read
}

/// `comes` of a `Folder` whose heavy version comes too slowly to play on, and
/// the others fast.
fn heavy_slow(asked: &str) -> f64 {
    if asked.starts_with("heavy/") {
        0.2e6
    } else {
        100e6
    }
}

#[test]
fn as_it_plays_it_goes_on_in_the_version_that_comes_fast_enough() {
    let mut playing = Playing::new(2, |asked, _| Some(heavy_slow(asked)));
    let (read, err) = playing.read_on();
    assert_eq!(err, ffmpeg::Error::Eof);
    assert_eq!(read, all_packets(), "each packet once, in order");
    let asked = playing.asked();
    assert_eq!(asked[0], "heavy/segment0.ts");
    assert!(
        asked[1..].iter().all(|asked| !asked.starts_with("heavy/")),
        "{asked:?}"
    );
    let (version, fixed) = playing.reads();
    assert!(version != "heavy" && !fixed, "{version}, fixed: {fixed}");
}

/// The version it moves up to drops its first segment before it opens, as
/// that comes too slowly: it opens in the one the segment was dropped for.
#[test]
fn a_segment_dropped_as_its_version_opens_is_read_in_the_one_it_was_dropped_for() {
    let mut playing = Playing::new(0, |asked, _| {
        Some(if asked.starts_with("heavy/segment") {
            0.3e6
        } else {
            100e6
        })
    });
    let (read, err) = playing.read_on();
    assert_eq!(err, ffmpeg::Error::Eof);
    assert_eq!(read, all_packets(), "each packet once, in order");
    let asked = playing.asked();
    let heavy = asked.iter().filter(|asked| asked.starts_with("heavy/"));
    assert_eq!(heavy.count(), 1, "{asked:?}");
    assert_eq!(playing.reads(), ("middle", false));
}

#[test]
fn told_to_stop_as_it_opens_it_fails_and_fetches_no_more() {
    let playing = Playing::new(2, |_, stop| {
        stop.store(true, Ordering::SeqCst);
        Some(100e6)
    });
    assert!(playing.opened.is_err());
    assert!(playing.asked().is_empty(), "nothing after its playlist");
    let playing = Playing::new(2, |asked, stop| {
        stop.store(asked.ends_with(".ts"), Ordering::SeqCst);
        Some(100e6)
    });
    assert!(playing.opened.is_err());
    assert_eq!(playing.asked(), ["heavy/segment0.ts"]);
}

#[test]
fn told_to_stop_as_it_reads_it_fetches_no_more() {
    let mut playing = Playing::new(2, |asked, stop| {
        stop.store(asked == "heavy/segment2.ts", Ordering::SeqCst);
        Some(100e6)
    });
    let (read, err) = playing.read_on();
    assert!(read.len() < all_packets().len(), "{err}");
    let asked = [0, 1, 2].map(|number| format!("heavy/segment{number}.ts"));
    assert_eq!(playing.asked(), asked);
}

/// Told to stop as it opens the next version, as for a seek, it has the input
/// it read still, and goes on from there once it reads again.
#[test]
fn told_to_stop_as_it_switches_it_switches_once_it_reads_again() {
    let once = AtomicBool::new(true);
    let mut playing = Playing::new(2, move |asked, stop| {
        let switches = asked.ends_with(".ts") && !asked.starts_with("heavy/");
        if switches && once.swap(false, Ordering::SeqCst) {
            stop.store(true, Ordering::SeqCst);
        }
        Some(heavy_slow(asked))
    });
    let (mut read, err) = playing.read_on();
    assert_eq!(err, ffmpeg::Error::Exit);
    assert_eq!(playing.reads(), ("heavy", false));
    playing.stop.store(false, Ordering::SeqCst);
    let (rest, err) = playing.read_on();
    assert_eq!(err, ffmpeg::Error::Eof);
    assert_ne!(playing.reads().0, "heavy");
    read.extend(rest);
    assert_eq!(read, all_packets(), "each packet once, in order");
}

#[test]
fn a_version_whose_playlist_or_segments_are_gone_is_left_for_the_one_before() {
    for gone in [".m3u8", ".ts"] {
        let mut playing = Playing::new(2, move |asked, _| {
            let there = asked.starts_with("heavy/") || !asked.ends_with(gone);
            there.then(|| heavy_slow(asked))
        });
        let (read, err) = playing.read_on();
        assert_eq!(err, ffmpeg::Error::Eof, "{gone}");
        assert_eq!(read, all_packets(), "{gone} gone");
        assert_eq!(playing.reads(), ("heavy", true), "it switches no more");
    }
}

/// Where the version before opens no more either, it ends. It has the input it
/// read still, which knows that it switches no more.
#[test]
fn where_no_version_opens_it_ends_and_knows_it_switches_no_more() {
    let mut playing = Playing::new(2, |asked, _| {
        let there = asked.ends_with(".m3u8") || asked == "heavy/segment0.ts";
        there.then(|| heavy_slow(asked))
    });
    let (read, err) = playing.read_on();
    assert_eq!(err, ffmpeg::Error::Eof);
    assert!(all_packets().starts_with(&read), "its first segment");
    assert_eq!(playing.reads(), ("heavy", true));
}
