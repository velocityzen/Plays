//! The switching feed, on Apple's stream in `ignore/`.

use std::io;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::*;
use crate::clock::Time;
use crate::decoder::hls::{Version, data_url, versions};
use crate::decoder::segments::{Link, Network, Stop};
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

/// The address of `path` on `server`.
fn at(server: SocketAddr, path: &str) -> String {
    format!("http://{server}/{path}")
}

/// The versions of Apple's stream to switch between, from the heaviest.
fn ladder(server: SocketAddr) -> Ladder {
    let url = Url::parse(&at(server, "apple-bipbop-fmp4/master.m3u8")).unwrap();
    let master = testing::root().join("ignore/hls/apple-bipbop-fmp4/master.m3u8");
    let text = std::fs::read_to_string(master).unwrap();
    let ladder = versions(&text, &url, None).unwrap();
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
        stop: Stop,
    ) -> io::Result<Box<dyn Link>> {
        let offset = (options.iter())
            .find(|(key, _)| key == "offset")
            .and_then(|(_, value)| value.parse().ok());
        self.asked.lock().push((url.to_owned(), offset));
        let link = super::super::segments::Ffmpeg.connect(url, options, stop)?;
        Ok(Box::new(Slowed {
            link,
            time: self.time.clone(),
            rate: (self.rate)(url, offset),
        }))
    }
}

/// What a connection of `Throttled` brings.
struct Slowed {
    link: Box<dyn Link>,
    time: Time,
    rate: f64,
}

impl Link for Slowed {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = self.link.read(buffer)?;
        self.time
            .step(Duration::from_secs_f64(read as f64 * 8.0 / self.rate));
        Ok(read)
    }

    fn size(&self) -> Option<u64> {
        self.link.size()
    }
}

/// What fetches Apple's stream: `ahead` seconds always read ahead, each
/// segment as fast as `rate` says.
struct Rig {
    fetching: Arc<Fetching>,
    network: Arc<Throttled>,
    stopped: Arc<AtomicBool>,
}

impl Rig {
    fn new(
        bitrates: Vec<u64>,
        start: usize,
        ahead: f64,
        rate: impl Fn(&str, Option<u64>) -> f64 + Send + Sync + 'static,
    ) -> Self {
        let time = Time::stepped(Instant::now());
        let network = Arc::new(Throttled {
            time: time.clone(),
            rate: Box::new(rate),
            asked: Mutex::new(Vec::new()),
        });
        let stopped = Arc::new(AtomicBool::new(false));
        let stops = Arc::clone(&stopped);
        let fetching = Arc::new(Fetching {
            network: Arc::clone(&network) as Arc<dyn Network>,
            time,
            ahead: Arc::new(move || ahead),
            stop: Arc::new(move || stops.load(Ordering::Relaxed)),
            control: Mutex::new(Control::new(bitrates, start).unwrap()),
            name: "test".to_owned(),
        });
        Self {
            fetching,
            network,
            stopped,
        }
    }

    /// `ladder`, opened as it fetches.
    fn open(&self, ladder: Ladder) -> Versions {
        let (input, switching) = Switching::open_with(Arc::clone(&self.fetching), ladder).unwrap();
        Versions::new(input, switching)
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

    fn fixed(&self) -> bool {
        self.fetching.control.lock().fixed
    }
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
            Err(ffmpeg::Error::Eof) => break,
            Err(err) => panic!("read failed: {err}"),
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
    played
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
    assert_eq!(feed.reading.lock().version, 1);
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
    assert_eq!(feed.reading.lock().version, 0);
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
    assert!(!rig.fixed());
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
    assert_eq!(feed.reading.lock().version, 0, "fetched again in v2");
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
    assert_eq!(feed.reading.lock().version, 1, "the one it was dropped for");
    assert!(!rig.fixed());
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
    assert_eq!(feed.reading.lock().version, 1, "the one it was dropped for");
    assert!(!rig.fixed());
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
    assert_eq!(feed.reading.lock().version, 1);
    assert!(rig.fixed(), "no more switching");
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
    assert_eq!(feed.reading.lock().version, 1);
    assert!(rig.fixed(), "no more switching");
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
    assert_eq!(feed.reading.lock().version, 1);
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
    while feed.reading.lock().version == 1 && read < 2000 {
        feed.read().unwrap();
        read += 1;
    }
    assert_eq!(feed.reading.lock().version, 0);
    assert!(feed.reading.lock().lists[0].first > 0);
    let target = ((origin + 1.0) * AV_TIME_BASE) as i64;
    feed.seek_before(target, None).unwrap();
    assert_eq!(feed.reading.lock().lists[0].first, 0);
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
    while feed.reading.lock().version == 1 && read < 2000 {
        feed.read().unwrap();
        read += 1;
    }
    let (picture, sound) = {
        let reading = feed.reading.lock();
        (reading.lists[0].first, reading.lists[1].first)
    };
    assert!(sound > picture, "the sound from a later segment: {sound}");
    // Within the picture's first segment, before the sound's.
    let into = picture as f64 * 6.0 + 1.0;
    let target = ((origin + into) * AV_TIME_BASE) as i64;
    feed.seek_before(target, None).unwrap();
    assert_eq!(feed.reading.lock().lists[1].first, picture);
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
    while feed.reading.lock().reached[0] < 2 {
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
    while feed.reading.lock().reached[0] < 2 {
        feed.read().unwrap();
    }
    assert_eq!(feed.reading.lock().ending, None, "two segments in v4");
    let target = ((origin + 1.0) * AV_TIME_BASE) as i64;
    feed.seek_before(target, None).unwrap();
    while feed.reading.lock().ending.is_none() {
        feed.read().unwrap();
    }
    let ending = feed.reading.lock().ending.unwrap();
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
    while feed.reading.lock().ending.is_none() && read < 2000 {
        feed.read().unwrap();
        read += 1;
    }
    assert_eq!(feed.reading.lock().version, 1, "still to switch");
    let target = ((origin + 20.0) * AV_TIME_BASE) as i64;
    feed.seek_before(target, None).unwrap();
    {
        let reading = feed.reading.lock();
        assert_eq!(reading.version, 0);
        assert_eq!(reading.lists[0].first, 3, "the segment 20 s is in");
    }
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
