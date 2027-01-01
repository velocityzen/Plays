//! The switching feed, on Apple's stream in `ignore/`.

use std::io;
use std::net::SocketAddr;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use super::*;
use crate::clock::Time;
use crate::decoder::fetch::Fetched;
use crate::decoder::ladder::{Reach, Version, data_url, ladders};
use crate::decoder::segments::{Link, Network};
use crate::testing::{self, http};

/// The byte where each of `v4`'s segments starts, past its map.
const V4: [u64; 5] = [718, 831_149, 1_659_132, 2_485_311, 3_313_055];
/// The byte where each of `v2`'s segments starts.
const V2: [u64; 5] = [719, 274_920, 555_371, 837_703, 1_113_060];

/// Apple's fragmented MP4 stream, `hls/apple-bipbop-fmp4` in `ignore`:
/// versions `v2` and `v4`, of 480x270 and 768x432, sound in `a1` and
/// subtitles in `s1`, five segments of 6 s each, served; none, said so,
/// where it isn't there.
fn served() -> Option<SocketAddr> {
    let master = testing::ignored("hls/apple-bipbop-fmp4/master.m3u8")?;
    let hls = master.parent()?.parent()?.to_path_buf();
    ffmpeg::init().unwrap();
    Some(http::serve(hls, None))
}

/// Apple's stream served live from `time`'s now, as `served` serves it.
/// Its server lists `window` segments of each playlist. The last it lists
/// is its third at first, then one more every 6 s of `time`, up to its
/// fifth, the last. Then it lists none more, or ends the list if `ends`.
fn served_live(time: &Time, window: usize, ends: bool) -> Option<SocketAddr> {
    served_live_behind(time, window, ends, 0)
}

/// As `served_live`, its sound's playlist `behind` segments behind the
/// others'.
fn served_live_behind(time: &Time, window: usize, ends: bool, behind: usize) -> Option<SocketAddr> {
    served_live_as(time, window, ends, behind, |_| true)
}

/// As `served_live_behind`, answering nothing for a playlist where
/// `answers`, given its path, says not to.
fn served_live_as(
    time: &Time,
    window: usize,
    ends: bool,
    behind: usize,
    answers: impl Fn(&str) -> bool + Send + Sync + 'static,
) -> Option<SocketAddr> {
    let master = testing::ignored("hls/apple-bipbop-fmp4/master.m3u8")?;
    let hls = master.parent()?.parent()?.to_path_buf();
    ffmpeg::init().unwrap();
    let (time, began, files) = (time.clone(), time.now(), hls.clone());
    Some(http::serve_made(hls, move |path| {
        let path = path.trim_start_matches('/');
        if !path.ends_with(".m3u8") || path.ends_with("master.m3u8") {
            return None;
        }
        if !answers(path) {
            return Some(Vec::new());
        }
        let text = std::fs::read_to_string(files.join(path)).ok()?;
        let elapsed = time.now().saturating_duration_since(began).as_secs_f64();
        let behind = if path.contains("/a1/") { behind } else { 0 };
        let last = (3 + (elapsed / 6.0) as usize).saturating_sub(behind).min(5);
        let first = last.saturating_sub(window);
        Some(live(&text, first..last, ends && last == 5).into_bytes())
    }))
}

/// The playlist `text`, which ends, as a live stream's server lists it:
/// its segments in `listed`, numbered from 1 as Apple's are, and its end
/// if `ends`.
fn live(text: &str, listed: std::ops::Range<usize>, ends: bool) -> String {
    let lines: Vec<&str> = (text.lines())
        .map(str::trim)
        .filter(|line| !line.is_empty() && *line != "#EXT-X-ENDLIST")
        .collect();
    let first = (lines.iter())
        .position(|line| line.starts_with("#EXTINF"))
        .unwrap();
    let mut live = String::new();
    for line in &lines[..first] {
        if !line.starts_with("#EXT-X-PLAYLIST-TYPE") && !line.starts_with("#EXT-X-MEDIA-SEQUENCE") {
            live += &format!("{line}\n");
        }
    }
    live += &format!("#EXT-X-MEDIA-SEQUENCE:{}\n", listed.start + 1);
    let (mut segments, mut segment) = (Vec::new(), String::new());
    for line in &lines[first..] {
        segment += &format!("{line}\n");
        if !line.starts_with('#') {
            segments.push(std::mem::take(&mut segment));
        }
    }
    live += &segments[listed].concat();
    if ends {
        live += "#EXT-X-ENDLIST\n";
    }
    live
}

/// The address of `path` on `server`.
fn at(server: SocketAddr, path: &str) -> String {
    format!("http://{server}/{path}")
}

/// The versions of Apple's stream to switch between, from the heaviest.
fn ladder(server: SocketAddr) -> Ladder {
    let url = Url::parse(&at(server, "apple-bipbop-fmp4/master.m3u8")).unwrap();
    let master = testing::root().join("ignore/hls/apple-bipbop-fmp4/master.m3u8");
    let text = std::fs::read_to_string(master).unwrap();
    let ladder = ladders(
        &hls::Master::parse(&text, &url).unwrap(),
        Reach::Network,
        None,
        true,
    )
    .remove(0);
    assert_eq!(ladder.start, 1);
    ladder
}

/// How fast a segment comes, by its address and where it starts, in bits
/// a second.
type Rate = Box<dyn Fn(&str, Option<u64>) -> f64 + Send + Sync>;

/// The network, through FFmpeg, as fast as `rate` says for each segment
/// (its address and where it starts), on a time it steps as it brings
/// it.
struct Throttled {
    time: Time,
    rate: Rate,
    /// What it was asked for: each address, and where it starts.
    asked: Mutex<Vec<(String, Option<u64>)>>,
}

impl Network for Throttled {
    fn connect(
        &self,
        url: &str,
        options: &[(String, String)],
        stop: &dyn Fn() -> bool,
    ) -> io::Result<Box<dyn Link>> {
        let offset = (options.iter())
            .find(|(key, _)| key == "offset")
            .and_then(|(_, value)| value.parse().ok());
        self.asked.lock().push((url.to_owned(), offset));
        let link = super::super::segments::Ffmpeg::default().connect(url, options, stop)?;
        Ok(Box::new(Slowed {
            link,
            time: self.time.clone(),
            rate: (self.rate)(url, offset),
        }))
    }

    fn fetch(
        &self,
        url: &str,
        limit: usize,
        stop: &dyn Fn() -> bool,
    ) -> anyhow::Result<Option<Fetched>> {
        super::super::segments::Ffmpeg::default().fetch(url, limit, stop)
    }
}

/// What a connection of `Throttled` brings.
struct Slowed {
    link: Box<dyn Link>,
    time: Time,
    rate: f64,
}

impl Link for Slowed {
    fn read(&mut self, buffer: &mut [u8], stop: &dyn Fn() -> bool) -> io::Result<usize> {
        let read = self.link.read(buffer, stop)?;
        self.time
            .step(Duration::from_secs_f64(read as f64 * 8.0 / self.rate));
        Ok(read)
    }

    fn size(&self) -> Option<u64> {
        self.link.size()
    }
}

/// What fetches Apple's stream: `ahead` seconds always read ahead, each
/// segment as fast as `rate` says. A wait for a live stream's server
/// steps its time on to the wait's end.
struct Rig {
    fetching: Arc<Fetching>,
    /// What picks the versions of what it opens, at first.
    control: Control,
    network: Arc<Throttled>,
    stopped: Arc<AtomicBool>,
    /// How many times it waited.
    waited: Arc<AtomicUsize>,
    /// How many waits it stops after.
    most_waits: Arc<AtomicUsize>,
}

impl Rig {
    fn new(
        bitrates: Vec<u64>,
        start: usize,
        ahead: f64,
        rate: impl Fn(&str, Option<u64>) -> f64 + Send + Sync + 'static,
    ) -> Self {
        Self::on(Time::stepped(Instant::now()), bitrates, start, ahead, rate)
    }

    /// As `new`, on `time`.
    fn on(
        time: Time,
        bitrates: Vec<u64>,
        start: usize,
        ahead: f64,
        rate: impl Fn(&str, Option<u64>) -> f64 + Send + Sync + 'static,
    ) -> Self {
        let network = Arc::new(Throttled {
            time: time.clone(),
            rate: Box::new(rate),
            asked: Mutex::new(Vec::new()),
        });
        let stopped = Arc::new(AtomicBool::new(false));
        let waited = Arc::new(AtomicUsize::new(0));
        let most_waits = Arc::new(AtomicUsize::new(usize::MAX));
        let stops = Arc::clone(&stopped);
        let (steps, waits, most, stopping) = (
            time.clone(),
            Arc::clone(&waited),
            Arc::clone(&most_waits),
            Arc::clone(&stopped),
        );
        let fetching = Arc::new(Fetching {
            network: Arc::clone(&network) as Arc<dyn Network>,
            time,
            ahead: Arc::new(move || ahead),
            stop: Arc::new(move || stops.load(Ordering::Relaxed)),
            wait: Arc::new(move |until: Instant| {
                steps.step_to(until.max(steps.now()));
                let waited = waits.fetch_add(1, Ordering::Relaxed) + 1;
                if waited >= most.load(Ordering::Relaxed) {
                    stopping.store(true, Ordering::Relaxed);
                }
            }),
            held: HELD,
            downloads: None,
            name: "test".to_owned(),
            missed: OnceLock::new(),
        });
        Self {
            fetching,
            control: Control::new(bitrates, start).unwrap(),
            network,
            stopped,
            waited,
            most_waits,
        }
    }

    /// How many times it waited for a live stream's server.
    fn waited(&self) -> usize {
        self.waited.load(Ordering::Relaxed)
    }

    /// `ladder`, opened as it fetches.
    fn open(&self, ladder: Ladder) -> Versions {
        let (fetching, control) = (Arc::clone(&self.fetching), self.control.clone());
        Versions::new(Switching::open_with(fetching, control, ladder, None, false).unwrap())
    }

    /// Whether it asked for a segment of `path` from `offset`.
    fn asked(&self, path: &str, offset: Option<u64>) -> bool {
        self.times_asked(path, offset) > 0
    }

    /// How many times it asked for a segment of `path` from `offset`.
    fn times_asked(&self, path: &str, offset: Option<u64>) -> usize {
        let asked = self.network.asked.lock();
        (asked.iter())
            .filter(|(url, from)| url.ends_with(path) && *from == offset)
            .count()
    }
}

/// Whether `feed` switches no more.
fn fixed(feed: &Versions) -> bool {
    feed.input.server().control.fixed
}

/// The bitrates of `ladder`'s versions.
fn bitrates(ladder: &Ladder) -> Vec<u64> {
    ladder
        .versions
        .iter()
        .map(|version| version.bandwidth)
        .collect()
}

/// A packet read: where it starts, in seconds, whether it is a keyframe,
/// and whether it brings its stream a new setup.
#[derive(Debug)]
struct Read {
    start: f64,
    key: bool,
    setup: bool,
}

/// The packets of each stream of `feed` read to its end, by kind.
struct Played {
    video: Vec<Read>,
    sound: Vec<Read>,
}

/// Read `feed` to its end, or `most` packets.
fn play(feed: &mut Versions, most: usize) -> Played {
    let (played, err) = play_to(feed, most);
    assert!(
        matches!(err, None | Some(ffmpeg::Error::Eof)),
        "read failed: {err:?}"
    );
    played
}

/// Read `feed` to its end, or till it fails, or `most` packets: what it
/// read, and how it failed.
fn play_to(feed: &mut Versions, most: usize) -> (Played, Option<ffmpeg::Error>) {
    let kinds: Vec<media::Type> = feed
        .splice
        .streams()
        .iter()
        .map(|stream| stream.medium)
        .collect();
    let bases: Vec<f64> = (feed.splice.streams().iter())
        .map(|stream| f64::from(stream.time_base))
        .collect();
    let mut played = Played {
        video: Vec::new(),
        sound: Vec::new(),
    };
    for _ in 0..most {
        let packet = match feed.read() {
            Ok(packet) => packet,
            Err(err) => return (played, Some(err)),
        };
        let index = packet.stream();
        let Some(start) = packet.pts() else {
            continue;
        };
        let kind = ffmpeg::ffi::AVPacketSideDataType::AV_PKT_DATA_NEW_EXTRADATA as u32;
        let read = Read {
            start: start as f64 * bases[index],
            key: packet.is_key(),
            setup: ffmpeg_safe::packet_side_data(&packet).any(|(side, _)| side == kind),
        };
        match kinds[index] {
            media::Type::Video => played.video.push(read),
            media::Type::Audio => played.sound.push(read),
            _ => {}
        }
    }
    (played, None)
}

/// Where each of `reads` starts, in order.
fn starts(reads: &[Read]) -> Vec<f64> {
    let mut starts: Vec<f64> = reads.iter().map(|read| read.start).collect();
    starts.sort_by(f64::total_cmp);
    starts
}

/// Whether `reads` are those of `whole` from `from` seconds on: each
/// once, none left out.
fn the_same(reads: &[Read], whole: &[Read], from: f64) -> bool {
    let whole: Vec<f64> = starts(whole)
        .into_iter()
        .filter(|&start| start >= from)
        .collect();
    let reads = starts(reads);
    reads.len() == whole.len() && reads.iter().zip(&whole).all(|(a, b)| (a - b).abs() < 1e-3)
}

/// Apple's stream read whole, in its heaviest version.
fn whole(server: SocketAddr) -> Played {
    let ladder = ladder(server);
    let rig = Rig::new(bitrates(&ladder), 1, 8.0, |_, _| 100e6);
    let mut feed = rig.open(ladder);
    let played = play(&mut feed, usize::MAX);
    assert_eq!(feed.reading().version, 1);
    assert_eq!(played.video.len(), 900, "30 s at 30 frames a second");
    played
}

#[test]
fn it_plays_on_in_the_version_the_throughput_keeps_up_with() {
    let Some(server) = served() else { return };
    let ladder = ladder(server);
    let whole = whole(server);
    let rig = Rig::new(bitrates(&ladder), 1, 8.0, |_, _| 1e6);
    let mut feed = rig.open(ladder);
    let origin = feed.origin;
    let played = play(&mut feed, usize::MAX);
    assert_eq!(feed.reading().version, 0);
    assert!(rig.asked("v4/main.mp4", Some(V4[0])), "started in v4");
    assert!(!rig.asked("v4/main.mp4", Some(V4[1])), "not on in v4");
    assert!(rig.asked("v2/main.mp4", Some(V2[1])), "on in v2");
    assert!(!rig.asked("v2/main.mp4", Some(V2[0])));
    assert!(the_same(&played.video, &whole.video, 0.0));
    assert!(the_same(&played.sound, &whole.sound, 0.0));
    let setups: Vec<f64> = (played.video.iter())
        .filter(|read| read.setup)
        .map(|read| read.start - origin)
        .collect();
    let keyframes: Vec<f64> = (played.video.iter())
        .filter(|read| read.key && read.start - origin > 5.0)
        .map(|read| read.start - origin)
        .collect();
    assert!(
        (setups[0] - 6.0).abs() < 1.0,
        "from its second segment: {setups:?}"
    );
    assert_eq!(
        setups, keyframes,
        "the new version's setup with each keyframe"
    );
    assert!(!fixed(&feed));
}

#[test]
fn it_stays_in_the_heaviest_version_the_throughput_keeps_up_with() {
    let Some(server) = served() else { return };
    let played = whole(server);
    assert!(played.video.iter().all(|read| !read.setup));
    assert_eq!(played.sound.len(), 1405);
}

#[test]
fn a_segment_coming_too_slowly_is_dropped_for_a_lighter_version() {
    let Some(server) = served() else { return };
    let ladder = ladder(server);
    let rig = Rig::new(bitrates(&ladder), 1, 10.0, |url, offset| {
        if url.contains("/v4/") && offset != Some(V4[0]) {
            0.5e6
        } else {
            100e6
        }
    });
    let mut feed = rig.open(ladder);
    let played = play(&mut feed, usize::MAX);
    assert!(rig.asked("v4/main.mp4", Some(V4[1])), "asked for in v4");
    assert!(
        rig.asked("v2/main.mp4", Some(V2[1])),
        "asked for again in v2"
    );
    assert_eq!(feed.reading().version, 0, "fetched again in v2");
    let whole = whole(server);
    assert!(the_same(&played.video, &whole.video, 0.0));
    assert!(the_same(&played.sound, &whole.sound, 0.0));
}

#[test]
fn a_segment_dropped_as_a_version_opens_goes_on_in_the_one_it_was_dropped_for() {
    let Some(server) = served() else { return };
    let mut ladder = ladder(server);
    // v2 twice, as the lightest and the middle version, and v4 above.
    let v2 = &ladder.versions[0];
    let listed = |bandwidth| Version {
        bandwidth,
        short_side: v2.short_side,
        playlist: v2.playlist.clone(),
        master: v2.master.clone(),
    };
    let twice = [listed(100_000), listed(300_000)];
    ladder.versions.splice(0..1, twice);
    ladder.start = 0;
    let rig = Rig::new(bitrates(&ladder), 0, 8.0, |url, _| {
        if url.contains("/v4/") { 0.5e6 } else { 100e6 }
    });
    let mut feed = rig.open(ladder);
    let played = play(&mut feed, usize::MAX);
    assert!(
        (V4.iter()).any(|&offset| rig.asked("v4/main.mp4", Some(offset))),
        "switched up to v4"
    );
    assert_eq!(feed.reading().version, 1, "the one it was dropped for");
    assert!(!fixed(&feed));
    let whole = whole(server);
    assert!(the_same(&played.video, &whole.video, 0.0));
    assert!(the_same(&played.sound, &whole.sound, 0.0));
}

/// Apple's other stream's second version, `gear2`, its sound in its
/// picture's segments, as the versions `light`, `middle` and `heavy` of
/// 100 kbit/s, 300 kbit/s and 2 Mbit/s, served; none where it isn't there.
fn gears() -> Option<Ladder> {
    let gear = testing::ignored("hls/apple-bipbop-ts/gear2/prog_index.m3u8")?;
    let folder = std::env::temp_dir().join(format!("plays-gears-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let names = ["light", "middle", "heavy"];
    for name in names {
        let _ = std::fs::remove_file(folder.join(name));
        std::os::unix::fs::symlink(gear.parent()?, folder.join(name)).unwrap();
    }
    ffmpeg::init().unwrap();
    let server = http::serve(folder, None);
    let versions = (names.into_iter().zip([100_000, 300_000, 2_000_000]))
        .map(|(name, bandwidth)| {
            let playlist = format!("http://{server}/{name}/prog_index.m3u8");
            let master = format!("#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH={bandwidth}\n{playlist}\n");
            Version {
                bandwidth,
                short_side: None,
                playlist,
                master: data_url(&master),
            }
        })
        .collect();
    Some(Ladder {
        versions,
        start: 0,
        renditions: Vec::new(),
        variables: hls::Variables::default(),
        asks: None,
        reach: Reach::Network,
    })
}

#[test]
fn a_segment_dropped_as_a_version_that_needs_it_to_open_opens_goes_on_in_another() {
    let Some(ladder) = gears() else { return };
    let rig = Rig::new(bitrates(&ladder), 0, 8.0, |url, _| {
        if url.contains("/heavy/") {
            0.35e6
        } else {
            100e6
        }
    });
    let mut feed = rig.open(ladder);
    let played = play(&mut feed, usize::MAX);
    assert!(rig.asked("heavy/fileSequence1.ts", None), "switched up");
    assert_eq!(feed.reading().version, 1, "the one it was dropped for");
    assert!(!fixed(&feed));
    let mut alone = gears().unwrap();
    alone.versions.truncate(1);
    let whole = play(
        &mut Rig::new(vec![100_000], 0, 8.0, |_, _| 100e6).open(alone),
        usize::MAX,
    );
    assert!(the_same(&played.video, &whole.video, 0.0));
    assert!(the_same(&played.sound, &whole.sound, 0.0));
}

#[test]
fn a_version_that_will_not_open_plays_on_in_the_one_before() {
    let Some(server) = served() else { return };
    let mut ladder = ladder(server);
    let gone = at(server, "apple-bipbop-fmp4/gone/prog_index.m3u8");
    let master = format!("#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=541052\n{gone}\n");
    ladder.versions[0] = Version {
        bandwidth: 541_052,
        short_side: Some(270),
        playlist: gone,
        master: data_url(&master),
    };
    let rig = Rig::new(bitrates(&ladder), 1, 8.0, |_, _| 1e6);
    let mut feed = rig.open(ladder);
    let played = play(&mut feed, usize::MAX);
    assert_eq!(feed.reading().version, 1);
    assert!(fixed(&feed), "no more switching");
    let whole = whole(server);
    assert!(the_same(&played.video, &whole.video, 0.0));
    assert!(the_same(&played.sound, &whole.sound, 0.0));
}

#[test]
fn a_version_that_plays_otherwise_is_left_for_the_one_before() {
    let Some(server) = served() else { return };
    let mut ladder = ladder(server);
    // Apple's other stream, its sound in its picture's segments.
    let gear = at(server, "apple-bipbop-ts/gear1/prog_index.m3u8");
    let master = format!("#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=232370\n{gear}\n");
    ladder.versions[0] = Version {
        bandwidth: 232_370,
        short_side: None,
        playlist: gear,
        master: data_url(&master),
    };
    let rig = Rig::new(bitrates(&ladder), 1, 8.0, |_, _| 0.5e6);
    let mut feed = rig.open(ladder);
    let played = play(&mut feed, usize::MAX);
    assert_eq!(feed.reading().version, 1);
    assert!(fixed(&feed), "no more switching");
    assert!(the_same(&played.video, &whole(server).video, 0.0));
}

#[test]
fn a_seek_within_what_it_reads_lands_in_the_same_input() {
    let Some(server) = served() else { return };
    let ladder = ladder(server);
    let rig = Rig::new(bitrates(&ladder), 1, 8.0, |_, _| 100e6);
    let mut feed = rig.open(ladder);
    let origin = feed.origin;
    play(&mut feed, 50);
    let target = ((origin + 20.0) * AV_TIME_BASE) as i64;
    feed.seek_before(target, None).unwrap();
    let played = play(&mut feed, usize::MAX);
    let first = played
        .video
        .iter()
        .map(|read| read.start)
        .fold(f64::MAX, f64::min);
    assert!(
        (origin + 14.0..=origin + 20.0).contains(&first),
        "{}",
        first - origin
    );
    assert!(the_same(&played.video, &whole(server).video, first));
    assert_eq!(feed.reading().version, 1);
}

#[test]
fn a_seek_before_what_it_reads_opens_the_version_again_there() {
    let Some(server) = served() else { return };
    let ladder = ladder(server);
    let rig = Rig::new(bitrates(&ladder), 1, 8.0, |_, _| 1e6);
    let mut feed = rig.open(ladder);
    let origin = feed.origin;
    // On in v2 from its second segment.
    let mut read = 0;
    while feed.reading().version == 1 && read < 2000 {
        feed.read().unwrap();
        read += 1;
    }
    assert_eq!(feed.reading().version, 0);
    assert!(feed.reading().lists[0].first > 0);
    let target = ((origin + 1.0) * AV_TIME_BASE) as i64;
    feed.seek_before(target, None).unwrap();
    assert_eq!(feed.reading().lists[0].first, 0);
    let played = play(&mut feed, usize::MAX);
    let whole = whole(server);
    assert!(the_same(&played.video, &whole.video, 0.0));
    assert!(the_same(&played.sound, &whole.sound, 0.0));
    assert_eq!(
        rig.times_asked("v2/main.mp4", Some(V2[0])),
        1,
        "v2 from its start, where it opened"
    );
}

#[test]
fn a_seek_before_what_the_sound_reads_opens_the_version_again_there() {
    let Some(server) = served() else { return };
    let ladder = ladder(server);
    let rig = Rig::new(bitrates(&ladder), 1, 8.0, |_, _| 1e6);
    let mut feed = rig.open(ladder);
    let origin = feed.origin;
    let mut read = 0;
    while feed.reading().version == 1 && read < 2000 {
        feed.read().unwrap();
        read += 1;
    }
    let lists = &feed.reading().lists;
    let (picture, sound) = (lists[0].first, lists[1].first);
    assert!(sound > picture, "the sound from a later segment: {sound}");
    // Within the picture's first segment, before the sound's.
    let into = picture as f64 * 6.0 + 1.0;
    let target = ((origin + into) * AV_TIME_BASE) as i64;
    feed.seek_before(target, None).unwrap();
    assert_eq!(feed.reading().lists[1].first, picture);
    let played = play(&mut feed, usize::MAX);
    let whole = whole(server);
    let first = starts(&played.video)[0];
    assert!(the_same(&played.video, &whole.video, first));
    let from = starts(&played.sound)[0];
    assert!(
        from <= first + 0.1,
        "sound from {from}, picture from {first}"
    );
    assert!(the_same(&played.sound, &whole.sound, from));
}

#[test]
fn after_a_seek_its_first_segment_comes_as_it_is_read_however_slowly() {
    let Some(server) = served() else { return };
    let ladder = ladder(server);
    let rig = Rig::new(bitrates(&ladder), 1, 8.0, |url, offset| {
        if url.contains("/v4/") && offset == Some(V4[3]) {
            0.3e6
        } else {
            100e6
        }
    });
    let mut feed = rig.open(ladder);
    let origin = feed.origin;
    while feed.reading().reached[0] < 2 {
        feed.read().unwrap();
    }
    let target = ((origin + 19.0) * AV_TIME_BASE) as i64;
    feed.seek_before(target, None).unwrap();
    let played = play(&mut feed, usize::MAX);
    assert_eq!(rig.times_asked("v4/main.mp4", Some(V4[3])), 1);
    assert!(!rig.asked("v2/main.mp4", Some(V2[3])), "not dropped");
    let first = starts(&played.video)[0];
    assert!(the_same(&played.video, &whole(server).video, first));
}

#[test]
fn after_a_seek_it_waits_for_two_segments_again_to_move_down_for_what_is_ahead() {
    let Some(server) = served() else { return };
    let ladder = ladder(server);
    let rig = Rig::new(bitrates(&ladder), 1, 2.0, |_, _| 3e6);
    let mut feed = rig.open(ladder);
    let origin = feed.origin;
    while feed.reading().reached[0] < 2 {
        feed.read().unwrap();
    }
    assert_eq!(feed.reading().ending, None, "two segments in v4");
    let target = ((origin + 1.0) * AV_TIME_BASE) as i64;
    feed.seek_before(target, None).unwrap();
    while feed.reading().ending.is_none() {
        feed.read().unwrap();
    }
    let ending = feed.reading().ending.unwrap();
    assert_eq!((ending.version, ending.at), (0, 2), "as from the start");
    assert_eq!(rig.times_asked("v4/main.mp4", Some(V4[1])), 2);
}

#[test]
fn a_seek_as_it_is_to_switch_lands_in_the_version_it_switches_to() {
    let Some(server) = served() else { return };
    let ladder = ladder(server);
    let rig = Rig::new(bitrates(&ladder), 1, 8.0, |_, _| 1e6);
    let mut feed = rig.open(ladder);
    let origin = feed.origin;
    let mut read = 0;
    while feed.reading().ending.is_none() && read < 2000 {
        feed.read().unwrap();
        read += 1;
    }
    assert_eq!(feed.reading().version, 1, "still to switch");
    let target = ((origin + 20.0) * AV_TIME_BASE) as i64;
    feed.seek_before(target, None).unwrap();
    let reading = feed.reading();
    assert_eq!(reading.version, 0);
    assert_eq!(reading.lists[0].first, 3, "the segment 20 s is in");
    let played = play(&mut feed, usize::MAX);
    assert!(the_same(&played.video, &whole(server).video, origin + 18.0));
}

#[test]
fn told_to_stop_it_reads_no_more() {
    let Some(server) = served() else { return };
    let ladder = ladder(server);
    let rig = Rig::new(bitrates(&ladder), 1, 8.0, |_, _| 100e6);
    let mut feed = rig.open(ladder);
    play(&mut feed, 10);
    rig.stopped.store(true, Ordering::Relaxed);
    let asked = rig.network.asked.lock().len();
    let ended = std::iter::repeat_with(|| feed.read())
        .take(10_000)
        .any(|read| read.is_err());
    assert!(ended, "it reads what it has, then ends");
    assert_eq!(rig.network.asked.lock().len(), asked, "fetching no more");
}

/// Where each of `reads` from `from` seconds and before `to` starts,
/// counted from where the first starts.
fn starts_within(reads: &[Read], from: f64, to: f64) -> Vec<f64> {
    let starts = starts(reads);
    let zero = starts[0];
    (starts.into_iter())
        .filter(|&start| start >= zero + from - 1e-3 && start < zero + to - 1e-3)
        .collect()
}

/// Whether `reads` are those of `whole` from `from` seconds on, counted
/// from where its first starts, as `the_same`.
fn the_same_after(reads: &[Read], whole: &[Read], from: f64) -> bool {
    the_same(reads, whole, starts(whole)[0] + from - 1e-3)
}

/// The index and time base of `feed`'s picture.
fn picture(feed: &Versions) -> (usize, f64) {
    let streams = feed.splice.streams();
    let index = (streams.iter())
        .position(|stream| stream.medium == media::Type::Video)
        .unwrap();
    (index, f64::from(streams[index].time_base))
}

#[test]
fn a_live_stream_plays_on_as_its_server_lists_more() {
    let time = Time::stepped(Instant::now());
    let Some(server) = served_live(&time, 2, true) else {
        return;
    };
    let whole = whole(served().unwrap());
    let ladder = ladder(server);
    let rig = Rig::on(time.clone(), bitrates(&ladder), 1, 8.0, |_, _| 100e6);
    let began = time.now();
    let mut feed = rig.open(ladder);
    assert!(
        feed.input.duration() <= 0,
        "no length, as a live input says"
    );
    assert!(
        (feed.input.streams()).all(|stream| super::super::demux::stream_end(&stream).is_none()),
        "nor any stream"
    );
    let played = play(&mut feed, usize::MAX);
    assert!(
        the_same_after(&played.video, &whole.video, 6.0),
        "from its second segment, the third from the end of the two listed, each once"
    );
    assert!(the_same_after(&played.sound, &whole.sound, 5.99));
    assert!(rig.waited() >= 2, "for its server to list more");
    let waited = time.now().saturating_duration_since(began);
    assert!(
        waited >= Duration::from_secs(12),
        "till it listed its fifth: {waited:?}"
    );
    assert_eq!(feed.reading().version, 1);
}

#[test]
fn a_live_stream_moves_down_to_the_version_numbered_alike() {
    let time = Time::stepped(Instant::now());
    let Some(server) = served_live(&time, 2, true) else {
        return;
    };
    let whole = whole(served().unwrap());
    let ladder = ladder(server);
    let rig = Rig::on(time, bitrates(&ladder), 1, 8.0, |_, _| 1e6);
    let mut feed = rig.open(ladder);
    let played = play(&mut feed, usize::MAX);
    assert_eq!(feed.reading().version, 0);
    assert!(rig.asked("v4/main.mp4", Some(V4[1])), "started in v4");
    assert!(!rig.asked("v4/main.mp4", Some(V4[2])), "not on in v4");
    assert!(
        rig.asked("v2/main.mp4", Some(V2[2])),
        "on in v2, numbered alike"
    );
    assert!(!rig.asked("v2/main.mp4", Some(V2[1])));
    assert!(the_same_after(&played.video, &whole.video, 6.0));
    assert!(the_same_after(&played.sound, &whole.sound, 5.99));
    assert!(!fixed(&feed));
}

#[test]
fn a_live_stream_whose_server_lists_no_more_waits_till_stopped() {
    let time = Time::stepped(Instant::now());
    let Some(server) = served_live(&time, 2, false) else {
        return;
    };
    let whole = whole(served().unwrap());
    let ladder = ladder(server);
    let rig = Rig::on(time, bitrates(&ladder), 1, 8.0, |_, _| 100e6);
    rig.most_waits.store(20, Ordering::Relaxed);
    let mut feed = rig.open(ladder);
    let (played, err) = play_to(&mut feed, usize::MAX);
    assert!(matches!(err, Some(ffmpeg::Error::Exit)), "{err:?}");
    assert_eq!(rig.waited(), 20, "waiting on till stopped");
    assert!(
        the_same_after(&played.video, &whole.video, 6.0),
        "all it listed"
    );
}

#[test]
fn a_live_stream_behind_what_its_server_keeps_goes_on_from_the_first_it_lists() {
    let time = Time::stepped(Instant::now());
    let Some(server) = served_live(&time, 1, true) else {
        return;
    };
    let whole = whole(served().unwrap());
    let ladder = ladder(server);
    let rig = Rig::on(time.clone(), bitrates(&ladder), 1, 8.0, |_, _| 100e6);
    let mut feed = rig.open(ladder);
    time.step(Duration::from_secs(12));
    let played = play(&mut feed, usize::MAX);
    let mut kept = starts_within(&whole.video, 12.0, 18.0);
    kept.extend(starts_within(&whole.video, 24.0, 30.0));
    assert_eq!(
        starts(&played.video),
        kept,
        "its third segment, then its fifth: its fourth is gone"
    );
}

#[test]
fn a_live_stream_goes_live_three_segments_from_the_end() {
    let time = Time::stepped(Instant::now());
    let Some(server) = served_live(&time, 3, false) else {
        return;
    };
    let whole = whole(served().unwrap());
    let ladder = ladder(server);
    let rig = Rig::on(time.clone(), bitrates(&ladder), 1, 8.0, |_, _| 100e6);
    let mut feed = rig.open(ladder);
    let played = play(&mut feed, 30);
    assert_eq!(
        starts(&played.video)[0],
        starts(&whole.video)[0],
        "from its first"
    );
    time.step(Duration::from_secs(12));
    let first = picture(&feed);
    let landing = feed.go_live(Some(first), "test");
    let third = starts_within(&whole.video, 12.0, 18.0)[0];
    assert_eq!(landing.keyframe, Some(third), "at its third of five");
    assert!(landing.error.is_none());
}

#[test]
fn a_stream_that_ends_does_not_go_live() {
    let Some(server) = served() else { return };
    let ladder = ladder(server);
    let rig = Rig::new(bitrates(&ladder), 1, 8.0, |_, _| 100e6);
    let mut feed = rig.open(ladder);
    let first = picture(&feed);
    let landing = feed.go_live(Some(first), "test");
    assert_eq!(landing.keyframe, None);
    assert!(landing.packets.is_empty(), "nothing read");
    let played = play(&mut feed, usize::MAX);
    assert_eq!(played.video.len(), 900, "it plays on from where it was");
}

#[test]
fn a_seek_back_in_a_live_stream_opens_where_its_server_lists_it_or_nearest() {
    let time = Time::stepped(Instant::now());
    let Some(server) = served_live(&time, 3, true) else {
        return;
    };
    let whole = whole(served().unwrap());
    let ladder = ladder(server);
    let rig = Rig::on(time, bitrates(&ladder), 1, 8.0, |_, _| 100e6);
    let mut feed = rig.open(ladder);
    let played = play(&mut feed, usize::MAX);
    assert!(the_same(&played.video, &whole.video, 0.0));
    let third = starts_within(&whole.video, 12.0, 18.0)[0];
    let zero = starts(&whole.video)[0];
    for seconds in [13.0, 2.0] {
        let target = ((zero + seconds) * AV_TIME_BASE) as i64;
        feed.seek_before(target, None).unwrap();
        let after = play(&mut feed, 40);
        assert_eq!(
            starts(&after.video)[0],
            third,
            "{seconds} s: at its third, the first its server still lists"
        );
    }
}

#[test]
fn a_live_stream_plays_its_sound_to_its_end_after_its_picture_ends() {
    let time = Time::stepped(Instant::now());
    let Some(server) = served_live_behind(&time, 2, true, 1) else {
        return;
    };
    let whole = whole(served().unwrap());
    let ladder = ladder(server);
    let rig = Rig::on(time, bitrates(&ladder), 1, 8.0, |_, _| 100e6);
    let mut feed = rig.open(ladder);
    let played = play(&mut feed, usize::MAX);
    assert!(the_same_after(&played.video, &whole.video, 6.0));
    assert!(
        the_same_after(&played.sound, &whole.sound, 5.99),
        "to its end, listed 6 s after the picture's"
    );
}

#[test]
fn a_live_stream_starts_three_segments_from_the_end_of_what_its_server_lists() {
    let time = Time::stepped(Instant::now());
    let Some(server) = served_live(&time, 5, false) else {
        return;
    };
    let whole = whole(served().unwrap());
    let ladder = ladder(server);
    let rig = Rig::on(time.clone(), bitrates(&ladder), 1, 8.0, |_, _| 100e6);
    rig.most_waits.store(1, Ordering::Relaxed);
    time.step(Duration::from_secs(12));
    let mut feed = rig.open(ladder);
    let (played, err) = play_to(&mut feed, usize::MAX);
    assert!(matches!(err, Some(ffmpeg::Error::Exit)), "{err:?}");
    assert!(
        the_same_after(&played.video, &whole.video, 12.0),
        "from its third of the five listed, each once"
    );
}

#[test]
fn a_seek_in_a_live_stream_opened_past_its_first_segment_lands_where_asked() {
    let time = Time::stepped(Instant::now());
    let Some(server) = served_live(&time, 5, false) else {
        return;
    };
    let whole = whole(served().unwrap());
    let ladder = ladder(server);
    let rig = Rig::on(time.clone(), bitrates(&ladder), 1, 8.0, |_, _| 100e6);
    time.step(Duration::from_secs(12));
    let mut feed = rig.open(ladder);
    play(&mut feed, 30);
    let zero = starts(&whole.video)[0];
    feed.seek_before(((zero + 19.0) * AV_TIME_BASE) as i64, None)
        .unwrap();
    let after = play(&mut feed, 40);
    let fourth = starts_within(&whole.video, 18.0, 24.0)[0];
    assert_eq!(starts(&after.video)[0], fourth, "19 s: in its fourth");
}

#[test]
fn a_seek_in_a_live_stream_past_what_its_input_lists_opens_where_its_server_lists_it() {
    let time = Time::stepped(Instant::now());
    let Some(server) = served_live(&time, 2, false) else {
        return;
    };
    let whole = whole(served().unwrap());
    let ladder = ladder(server);
    let rig = Rig::on(time.clone(), bitrates(&ladder), 1, 8.0, |_, _| 100e6);
    let mut feed = rig.open(ladder);
    play(&mut feed, 30);
    time.step(Duration::from_secs(12));
    let zero = starts(&whole.video)[0];
    feed.seek_before(((zero + 25.0) * AV_TIME_BASE) as i64, None)
        .unwrap();
    let after = play(&mut feed, 40);
    let fifth = starts_within(&whole.video, 24.0, 30.0)[0];
    assert_eq!(
        starts(&after.video)[0],
        fifth,
        "25 s: in its fifth, listed after it opened"
    );
}

#[test]
fn going_live_reads_its_playlist_again_however_young() {
    let time = Time::stepped(Instant::now());
    let Some(server) = served_live(&time, 3, false) else {
        return;
    };
    let whole = whole(served().unwrap());
    let ladder = ladder(server);
    let rig = Rig::on(time.clone(), bitrates(&ladder), 1, 8.0, |_, _| 100e6);
    time.step(Duration::from_secs(5));
    let mut feed = rig.open(ladder);
    play(&mut feed, 30);
    time.step(Duration::from_secs(1));
    let first = picture(&feed);
    let landing = feed.go_live(Some(first), "test");
    let second = starts_within(&whole.video, 6.0, 12.0)[0];
    assert_eq!(
        landing.keyframe,
        Some(second),
        "at its second, the first of three its server listed after its playlist was read"
    );
}

/// Apple's stream served live, as `served_live` serves it, two segments
/// at a time: its picture's playlist, once read, answers nothing again,
/// and stops what reads it first if `stops` is set by then.
fn served_live_once(time: &Time, stops: &Arc<OnceLock<Arc<AtomicBool>>>) -> Option<SocketAddr> {
    let (stops, read) = (Arc::clone(stops), AtomicBool::new(false));
    served_live_as(time, 2, false, 0, move |path| {
        if !path.contains("/v4/") || !read.swap(true, Ordering::Relaxed) {
            return true;
        }
        if let Some(stopped) = stops.get() {
            stopped.store(true, Ordering::Relaxed);
        }
        false
    })
}

#[test]
fn stopped_as_its_playlist_is_read_again_a_live_stream_stops_and_does_not_end() {
    let time = Time::stepped(Instant::now());
    let stops = Arc::default();
    let Some(server) = served_live_once(&time, &stops) else {
        return;
    };
    let ladder = ladder(server);
    let rig = Rig::on(time, bitrates(&ladder), 1, 8.0, |_, _| 100e6);
    stops.set(Arc::clone(&rig.stopped)).unwrap();
    let mut feed = rig.open(ladder);
    let (played, err) = play_to(&mut feed, usize::MAX);
    assert!(matches!(err, Some(ffmpeg::Error::Exit)), "stopped: {err:?}");
    assert_eq!(rig.waited(), 1, "read again after a wait");
    assert!(!played.video.is_empty(), "what it listed first");
}

#[test]
fn a_live_stream_whose_playlist_will_not_read_again_ends() {
    let time = Time::stepped(Instant::now());
    let Some(server) = served_live_once(&time, &Arc::default()) else {
        return;
    };
    let ladder = ladder(server);
    let rig = Rig::on(time, bitrates(&ladder), 1, 8.0, |_, _| 100e6);
    let mut feed = rig.open(ladder);
    let (played, err) = play_to(&mut feed, usize::MAX);
    assert!(matches!(err, Some(ffmpeg::Error::Eof)), "ended: {err:?}");
    assert_eq!(rig.waited(), 1);
    assert!(!played.video.is_empty(), "what it listed first");
}
