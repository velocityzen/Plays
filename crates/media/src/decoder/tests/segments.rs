use std::collections::HashMap;
use std::ffi::OsStr;
use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use url::Url;

use super::*;
use crate::decoder::fetch::tests::{KEY, encrypted};
use crate::decoder::open_input;
use crate::source::Source;
use crate::testing::made::{made_in, media_folder};
use crate::testing::{http, stream_media, test_folder};

/// Where the playlists and their segments are.
const BASE: &str = "http://example.test/";
/// The versions' bitrates, lightest first.
const BITRATES: [u64; 2] = [500_000, 4_000_000];
/// How many segments each playlist lists.
const SEGMENTS: usize = 4;
/// How much a read of the network gives at most.
const CHUNK: usize = 16 * 1024;

/// What a network was asked for: each address, and its byte range.
type Asked = Vec<(String, Option<(u64, u64)>)>;

/// A network that brings what it holds as fast as its rate says, on a time
/// it steps as it does, noting what it is asked for.
struct Paced {
    files: HashMap<String, Vec<u8>>,
    time: Time,
    /// In bits a second.
    rate: Arc<Mutex<f64>>,
    asked: Mutex<Asked>,
    /// How many bytes it brought.
    brought: Arc<AtomicUsize>,
    /// It sends a range on to the end of its file, as some servers do.
    past_ranges: AtomicBool,
    /// How many bytes it says each has, where that isn't what it has.
    says: Mutex<Option<u64>>,
}

impl Network for Paced {
    fn connect(
        &self,
        url: &str,
        options: &[(String, String)],
        stop: Stop,
    ) -> io::Result<Box<dyn Link>> {
        let number = |name: &str| option(options, name).and_then(|value| value.parse().ok());
        let range = number("offset").zip(number("end_offset"));
        self.asked.lock().push((url.to_owned(), range));
        let file = url.strip_prefix("crypto+").unwrap_or(url);
        let bytes = self.files.get(file).ok_or(io::ErrorKind::NotFound)?;
        let (from, to) = range.map_or((0, bytes.len()), |(from, to)| {
            (from as usize, bytes.len().min(to as usize))
        });
        let to = if self.past_ranges.load(Ordering::Relaxed) {
            bytes.len()
        } else {
            to
        };
        Ok(Box::new(Coming {
            says: self.says.lock().unwrap_or((to - from) as u64),
            bytes: bytes[from..to].to_vec(),
            at: 0,
            time: self.time.clone(),
            rate: Arc::clone(&self.rate),
            brought: Arc::clone(&self.brought),
            stop,
        }))
    }

    fn fetch(&self, url: &str, limit: usize, stop: Stop) -> anyhow::Result<Option<Fetched>> {
        Ffmpeg::default().fetch(url, limit, stop)
    }
}

/// What a connection of `Paced` brings.
struct Coming {
    says: u64,
    bytes: Vec<u8>,
    at: usize,
    time: Time,
    rate: Arc<Mutex<f64>>,
    brought: Arc<AtomicUsize>,
    stop: Stop,
}

impl Link for Coming {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if (self.stop)() {
            return Err(io::Error::other("stopped"));
        }
        let read = buffer.len().min(CHUNK).min(self.bytes.len() - self.at);
        buffer[..read].copy_from_slice(&self.bytes[self.at..self.at + read]);
        self.at += read;
        let rate = *self.rate.lock();
        self.time
            .step(Duration::from_secs_f64(read as f64 * 8.0 / rate));
        self.brought.fetch_add(read, Ordering::Relaxed);
        Ok(read)
    }

    fn size(&self) -> Option<u64> {
        Some(self.says)
    }
}

/// A playlist of segments `seconds` long, each in a file of its own under
/// `folder`.
fn listing(folder: &str, seconds: f64) -> String {
    let mut text = format!("#EXTM3U\n#EXT-X-TARGETDURATION:{}\n", seconds.ceil());
    for number in 0..SEGMENTS {
        text += &format!("#EXTINF:{seconds},\n{folder}/{number}.ts\n");
    }
    text + "#EXT-X-ENDLIST\n"
}

/// A playlist of the same segments, as byte ranges of one file, `size`
/// bytes each.
fn ranges(file: &str, size: usize) -> String {
    let mut text = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n".to_owned();
    for number in 0..SEGMENTS {
        text += &format!(
            "#EXTINF:6,\n#EXT-X-BYTERANGE:{size}@{}\n{file}\n",
            number * size
        );
    }
    text + "#EXT-X-ENDLIST\n"
}

/// Bytes that tell where in what they are: each its place, wrapped.
fn bytes(seed: usize, size: usize) -> Vec<u8> {
    (0..size).map(|at| ((at + seed * 7) % 251) as u8).collect()
}

/// Two versions, `v0` and `v1`, segments of version `v` of `sizes[v]`
/// bytes; a rendition, `a`, with segments of 10 000; and `v1` again as
/// byte ranges of one file, `r`.
struct Rig {
    net: Arc<Paced>,
    fetching: Arc<Fetching>,
    ahead: Arc<Mutex<f64>>,
    stopped: Arc<AtomicBool>,
}

impl Rig {
    fn new(sizes: [usize; 2], start: usize) -> Self {
        Self::holding(HELD, sizes, start)
    }

    /// One that holds `held` bytes of a segment at most.
    fn holding(held: usize, sizes: [usize; 2], start: usize) -> Self {
        let mut files = HashMap::new();
        for (folder, size) in [("v0", sizes[0]), ("v1", sizes[1]), ("a", 10_000)] {
            for number in 0..SEGMENTS {
                let file = bytes(number, size);
                files.insert(format!("{BASE}{folder}/{number}.ts"), file);
            }
        }
        let whole = (0..SEGMENTS).flat_map(|number| bytes(number, sizes[1]));
        files.insert(format!("{BASE}r.mp4"), whole.collect());
        files.insert(format!("{BASE}key.bin"), bytes(9, 16));
        let time = Time::stepped(Instant::now());
        let net = Arc::new(Paced {
            files,
            time: time.clone(),
            rate: Arc::new(Mutex::new(100e6)),
            asked: Mutex::new(Vec::new()),
            brought: Arc::new(AtomicUsize::new(0)),
            past_ranges: AtomicBool::new(false),
            says: Mutex::new(None),
        });
        let ahead = Arc::new(Mutex::new(8.0));
        let stopped = Arc::new(AtomicBool::new(false));
        let (reads, stops) = (Arc::clone(&ahead), Arc::clone(&stopped));
        let fetching = Arc::new(Fetching {
            network: Arc::clone(&net) as Arc<dyn Network>,
            time,
            ahead: Arc::new(move || *reads.lock()),
            stop: Arc::new(move || stops.load(Ordering::Relaxed)),
            wait: Arc::new(|_| {}),
            control: Mutex::new(Control::new(BITRATES.to_vec(), start).unwrap()),
            held,
            downloads: None,
            name: "test".to_owned(),
            missed: OnceLock::new(),
        });
        Self {
            net,
            fetching,
            ahead,
            stopped,
        }
    }

    /// Reading `version` from segment `first`, and the rendition from
    /// segment `rendition`, if it has one.
    fn reading(
        &self,
        version: usize,
        first: usize,
        rendition: Option<usize>,
        streams_first: bool,
    ) -> Arc<Mutex<Reading>> {
        let folder = format!("v{version}");
        let mut lists = vec![listed(
            &format!("{folder}.m3u8"),
            &listing(&folder, 6.0),
            first,
        )];
        if let Some(first) = rendition {
            lists.push(listed("a.m3u8", &listing("a", 6.0), first));
        }
        Arc::new(Mutex::new(Reading::new(version, lists, streams_first)))
    }

    /// What `reading` serves for `path`, opened with `options`.
    fn open(
        &self,
        reading: &Arc<Mutex<Reading>>,
        path: &str,
        options: &[(&str, String)],
    ) -> Option<ffmpeg_safe::Reader> {
        self.served(reading, path, options)
            .map(|served| served.reader)
    }

    /// What `reading` serves for `path`, opened with `options`, and where
    /// it starts.
    fn served(
        &self,
        reading: &Arc<Mutex<Reading>>,
        path: &str,
        options: &[(&str, String)],
    ) -> Option<ffmpeg_safe::Served> {
        let mut serving = serve(Arc::clone(&self.fetching), Arc::clone(reading));
        let options: Vec<(String, String)> = (options.iter())
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect();
        serving(&format!("{BASE}{path}"), &options)
    }

    /// All `reading` serves for `path`.
    fn read(&self, reading: &Arc<Mutex<Reading>>, path: &str) -> io::Result<Vec<u8>> {
        let mut read = Vec::new();
        let mut reader = self.open(reading, path, &[]).expect("served");
        reader.read_to_end(&mut read)?;
        Ok(read)
    }

    fn asked(&self) -> Asked {
        self.net.asked.lock().clone()
    }

    fn brought(&self) -> usize {
        self.net.brought.load(Ordering::Relaxed)
    }
}

/// An empty folder of its own for test `name`.
fn folder(name: &str) -> std::path::PathBuf {
    let id = std::process::id();
    let dir = std::env::temp_dir().join(format!("plays-segments-{id}-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The playlist `text`, at `path`, read from segment `first`.
fn listed(path: &str, text: &str, first: usize) -> Listed {
    let url = format!("{BASE}{path}");
    let playlist = MediaPlaylist::parse(text, &Url::parse(&url).unwrap(), None).unwrap();
    Listed {
        url,
        playlist: Arc::new(playlist),
        first,
    }
}

#[test]
fn each_rendition_goes_on_after_the_last_segment_it_read() {
    let lists = vec![
        listed("v1.m3u8", &listing("v1", 6.0), 0),
        listed("a.m3u8", &listing("a", 6.0), 0),
        listed("s.m3u8", &listing("s", 6.0), 0),
    ];
    let mut reading = Reading::new(1, lists, false);
    reading.reached = vec![3, 2, SEGMENTS];
    assert_eq!(
        reading.renditions_on(),
        [2, SEGMENTS as u64],
        "by number: one past the end opens at the last"
    );
}

#[test]
fn a_rendition_none_of_which_was_read_is_told_apart() {
    let lists = vec![
        listed("v1.m3u8", &listing("v1", 6.0), 1),
        listed("a.m3u8", &listing("a", 6.0), 1),
        listed("s.m3u8", &listing("s", 6.0), 2),
    ];
    let mut reading = Reading::new(1, lists, false);
    assert_eq!(reading.renditions_read(), [false, false]);
    reading.reached = vec![3, 2, 2];
    assert_eq!(reading.renditions_read(), [true, false]);
}

#[test]
fn a_wait_ends_when_its_time_comes_or_when_it_is_stopped() {
    let time = Time::stepped(Instant::now());
    let past = time.now();
    time.step(Duration::from_secs(1));
    wait_until(&time, past, &|| false);
    let later = time.now() + Duration::from_secs(60);
    wait_until(&time, later, &|| true);
    assert!(time.now() < later, "stopped, it waits no longer");
}

#[test]
fn it_serves_each_playlist_cut_where_it_is_read_from() {
    let rig = Rig::new([1000, 2000], 1);
    let reading = rig.reading(1, 2, Some(1), true);
    let mut cut = String::new();
    let mut served = rig.open(&reading, "v1.m3u8", &[]).expect("served");
    served.read_to_string(&mut cut).unwrap();
    assert_eq!(cut, super::cut(&reading.lock().lists[0].playlist, 2));
    assert!(cut.contains("#EXT-X-MEDIA-SEQUENCE:2"), "{cut}");
    let mut rendition = String::new();
    let mut served = rig.open(&reading, "a.m3u8", &[]).expect("served");
    served.read_to_string(&mut rendition).unwrap();
    assert_eq!(rendition, super::cut(&reading.lock().lists[1].playlist, 1));
    assert!(rig.asked().is_empty(), "nothing fetched");
}

#[test]
fn it_hands_on_the_first_segment_as_it_comes_and_holds_the_next_till_it_came() {
    let rig = Rig::new([10_000, 200_000], 1);
    let reading = rig.reading(1, 0, None, true);
    let mut first = rig.open(&reading, "v1/0.ts", &[]).expect("served");
    let mut some = [0; 1000];
    first.read_exact(&mut some).unwrap();
    assert!(rig.brought() < 200_000, "handed on as it came");
    let mut rest = some.to_vec();
    first.read_to_end(&mut rest).unwrap();
    assert_eq!(rest, bytes(0, 200_000));
    assert_eq!(reading.lock().reached, [1]);
    let mut next = rig.open(&reading, "v1/1.ts", &[]).expect("served");
    next.read_exact(&mut some).unwrap();
    assert_eq!(rig.brought(), 400_000, "held till all of it came");
    let mut rest = some.to_vec();
    next.read_to_end(&mut rest).unwrap();
    assert_eq!(rest, bytes(1, 200_000));
    let reading = reading.lock();
    assert_eq!(
        (reading.reached.as_slice(), reading.ending),
        (&[2][..], None)
    );
}

/// A film can be one segment. One as long as is held at most, or shorter,
/// is held whole, and of one longer, that much.
#[test]
fn of_a_segment_longer_than_it_holds_the_rest_comes_as_its_read() {
    let size = 200_000;
    for held in [size + 1, size, size - 1, 100_000, 1000] {
        let rig = Rig::holding(held, [10_000, size], 1);
        let reading = rig.reading(1, 0, None, false);
        let mut segment = rig.open(&reading, "v1/0.ts", &[]).expect("served");
        let mut read = vec![0; 500];
        segment.read_exact(&mut read).unwrap();
        assert_eq!(rig.brought(), held.min(size), "of {size}, {held} held");
        segment.read_to_end(&mut read).unwrap();
        assert!(read == bytes(0, size), "{held} held");
        let throughput = rig.fetching.control.lock().throughput.average();
        assert!(throughput.is_some(), "timed all the same, {held} held");
        assert_eq!(rig.read(&reading, "v1/1.ts").unwrap(), bytes(1, size));
        assert_eq!(reading.lock().reached, [2]);
        assert_eq!(reading.lock().ending, None);
    }
}

/// FFmpeg read some of it by then.
#[test]
fn a_slow_segment_is_dropped_only_while_all_that_came_is_held() {
    for (held, dropped) in [(3_000_000, true), (20_000, false)] {
        let rig = Rig::holding(held, [10_000, 3_000_000], 1);
        *rig.net.rate.lock() = 1e6;
        *rig.ahead.lock() = 10.0;
        let reading = rig.reading(1, 0, None, false);
        let read = rig.read(&reading, "v1/0.ts").unwrap();
        let whole = if dropped {
            Vec::new()
        } else {
            bytes(0, 3_000_000)
        };
        assert!(read == whole, "{} read, {held} held", read.len());
        assert_eq!(reading.lock().ending.is_some(), dropped, "{held} held");
    }
}

#[test]
fn it_ends_before_a_segment_it_picks_another_version_for() {
    let rig = Rig::new([10_000, 600_000], 1);
    *rig.net.rate.lock() = 1e6;
    let reading = rig.reading(1, 0, None, false);
    assert_eq!(rig.read(&reading, "v1/0.ts").unwrap(), bytes(0, 600_000));
    assert_eq!(rig.read(&reading, "v1/1.ts").unwrap(), Vec::<u8>::new());
    let reading = reading.lock();
    assert_eq!(
        reading.ending,
        Some(Ending { version: 0, at: 1 }),
        "picked as the throughput keeps up with"
    );
    assert_eq!(reading.reached, [1]);
    assert_eq!(rig.asked(), [(format!("{BASE}v1/0.ts"), None)]);
}

#[test]
fn after_two_segments_it_moves_down_where_what_is_ahead_would_run_out() {
    let rig = Rig::new([10_000, 600_000], 1);
    *rig.net.rate.lock() = 10e6;
    *rig.ahead.lock() = 2.0;
    let reading = rig.reading(1, 0, None, false);
    for number in 0..2 {
        let read = rig.read(&reading, &format!("v1/{number}.ts")).unwrap();
        assert_eq!(read, bytes(number, 600_000), "fast enough for v1");
    }
    assert_eq!(rig.read(&reading, "v1/2.ts").unwrap(), Vec::<u8>::new());
    assert_eq!(reading.lock().ending, Some(Ending { version: 0, at: 2 }));
}

#[test]
fn it_drops_a_segment_that_comes_too_slowly() {
    let rig = Rig::new([10_000, 3_000_000], 1);
    *rig.net.rate.lock() = 1e6;
    *rig.ahead.lock() = 10.0;
    let reading = rig.reading(1, 0, None, false);
    assert_eq!(rig.read(&reading, "v1/0.ts").unwrap(), Vec::<u8>::new());
    assert!(rig.brought() < 3_000_000, "dropped as it came");
    assert_eq!(reading.lock().ending, Some(Ending { version: 0, at: 0 }));
    assert_eq!(rig.fetching.control.lock().abr.version(), 0);
}

#[test]
fn it_keeps_a_slow_segment_with_much_ahead() {
    let rig = Rig::new([10_000, 3_000_000], 1);
    *rig.net.rate.lock() = 1e6;
    *rig.ahead.lock() = 20.0;
    let reading = rig.reading(1, 0, None, false);
    assert_eq!(rig.read(&reading, "v1/0.ts").unwrap(), bytes(0, 3_000_000));
    assert_eq!(reading.lock().ending, None);
}

#[test]
fn fixed_it_fetches_on_in_the_version_however_slowly() {
    let rig = Rig::new([10_000, 3_000_000], 1);
    *rig.net.rate.lock() = 1e6;
    *rig.ahead.lock() = 10.0;
    rig.fetching.control.lock().fixed = true;
    let reading = rig.reading(1, 0, None, false);
    assert_eq!(rig.read(&reading, "v1/0.ts").unwrap(), bytes(0, 3_000_000));
    assert_eq!(rig.read(&reading, "v1/1.ts").unwrap(), bytes(1, 3_000_000));
    assert_eq!(reading.lock().ending, None);
}

#[test]
fn it_fetches_each_segment_of_a_run_on_its_own() {
    let rig = Rig::new([10_000, 5000], 1);
    let lists = vec![listed("r.m3u8", &ranges("r.mp4", 5000), 0)];
    let reading = Arc::new(Mutex::new(Reading::new(1, lists, true)));
    let options = [
        ("offset", "0".to_owned()),
        ("end_offset", "15000".to_owned()),
    ];
    let mut run = rig.open(&reading, "r.mp4", &options).expect("served");
    let mut read = Vec::new();
    run.read_to_end(&mut read).unwrap();
    let whole: Vec<u8> = (0..3).flat_map(|number| bytes(number, 5000)).collect();
    assert_eq!(read, whole);
    let url = format!("{BASE}r.mp4");
    let asked = [0, 5000, 10_000].map(|from| (url.clone(), Some((from, from + 5000))));
    assert_eq!(rig.asked(), asked);
    assert_eq!(reading.lock().reached, [3]);
}

#[test]
fn it_reads_a_segment_no_further_than_its_range() {
    let rig = Rig::new([10_000, 5000], 1);
    rig.net.past_ranges.store(true, Ordering::Relaxed);
    let lists = vec![listed("r.m3u8", &ranges("r.mp4", 5000), 0)];
    let reading = Arc::new(Mutex::new(Reading::new(1, lists, false)));
    let options = [
        ("offset", "5000".to_owned()),
        ("end_offset", "10000".to_owned()),
    ];
    let mut segment = rig.open(&reading, "r.mp4", &options).expect("served");
    let mut read = Vec::new();
    segment.read_to_end(&mut read).unwrap();
    assert_eq!(read, bytes(1, 5000));
}

/// How long a segment is said to be, by its server or by its playlist, is
/// not how much memory it's given: that may be more than there is.
#[test]
fn a_segment_said_to_be_as_long_as_can_be_is_read_as_it_is() {
    for says in [u64::MAX, 1 << 62, 1 << 40] {
        let rig = Rig::new([10_000, 5000], 1);
        *rig.net.says.lock() = Some(says);
        let reading = rig.reading(1, 0, None, false);
        assert_eq!(rig.read(&reading, "v1/0.ts").unwrap(), bytes(0, 5000));

        let rig = Rig::new([10_000, 5000], 1);
        let text = ranges("r.mp4", 5000).replace(
            "#EXT-X-BYTERANGE:5000@15000",
            &format!("#EXT-X-BYTERANGE:{says}@15000"),
        );
        let lists = vec![listed("r.m3u8", &text, 0)];
        let reading = Arc::new(Mutex::new(Reading::new(1, lists, false)));
        let mut last = Vec::new();
        rig.open(&reading, "r.mp4", &[("offset", "15000".to_owned())])
            .expect("served")
            .read_to_end(&mut last)
            .unwrap();
        assert_eq!(last, bytes(3, 5000), "said to be {says} bytes");
    }
}

#[test]
fn asked_for_with_no_end_it_reads_that_segment_alone() {
    let rig = Rig::new([10_000, 5000], 1);
    let lists = vec![listed("r.m3u8", &ranges("r.mp4", 5000), 0)];
    let reading = Arc::new(Mutex::new(Reading::new(1, lists, true)));
    let mut segment = rig
        .open(&reading, "r.mp4", &[("offset", "5000".to_owned())])
        .expect("served");
    let mut read = Vec::new();
    segment.read_to_end(&mut read).unwrap();
    assert_eq!(read, bytes(1, 5000));
}

#[test]
fn a_run_ends_where_its_segments_stop_following_on() {
    let rig = Rig::new([10_000, 5000], 1);
    let text = ranges("r.mp4", 5000).replace("BYTERANGE:5000@10000", "BYTERANGE:4000@11000");
    let lists = vec![listed("r.m3u8", &text, 0)];
    let reading = Arc::new(Mutex::new(Reading::new(1, lists, true)));
    let options = [
        ("offset", "0".to_owned()),
        ("end_offset", "20000".to_owned()),
    ];
    let mut run = rig.open(&reading, "r.mp4", &options).expect("served");
    let mut read = Vec::new();
    run.read_to_end(&mut read).unwrap();
    assert_eq!(read.len(), 10_000, "the two that follow on");
}

#[test]
fn a_rendition_comes_as_it_comes_till_the_version_ends() {
    let rig = Rig::new([10_000, 600_000], 1);
    let reading = rig.reading(1, 0, Some(2), false);
    let mut segment = rig.open(&reading, "a/2.ts", &[]).expect("served");
    let mut some = [0; 1000];
    segment.read_exact(&mut some).unwrap();
    assert!(rig.brought() < 10_000, "handed on as it came");
    drop(segment);
    assert_eq!(reading.lock().reached, [0, 3]);
    reading.lock().ending = Some(Ending { version: 0, at: 1 });
    assert_eq!(rig.read(&reading, "a/3.ts").unwrap(), Vec::<u8>::new());
    assert_eq!(rig.read(&reading, "v1/0.ts").unwrap(), Vec::<u8>::new());
    assert_eq!(rig.asked(), [(format!("{BASE}a/2.ts"), None)]);
}

#[test]
fn it_serves_an_encrypted_segment_for_ffmpeg_to_decrypt() {
    let rig = Rig::new([10_000, 5000], 1);
    let reading = rig.reading(1, 0, None, true);
    let mut serving = serve(Arc::clone(&rig.fetching), Arc::clone(&reading));
    let address = format!("crypto+{BASE}v1/0.ts");
    let mut segment = serving(&address, &[("key".to_owned(), "00".to_owned())]).expect("served");
    let mut read = Vec::new();
    segment.reader.read_to_end(&mut read).unwrap();
    assert_eq!(read, bytes(0, 5000));
    assert_eq!(rig.asked(), [(address, None)]);
}

#[test]
fn it_leaves_ffmpeg_what_it_does_not_list() {
    let rig = Rig::new([10_000, 5000], 1);
    let reading = rig.reading(1, 0, None, true);
    for path in ["key.bin", "v0.m3u8", "v0/0.ts", "init.mp4"] {
        assert!(rig.open(&reading, path, &[]).is_none(), "{path}");
    }
    let mut serving = serve(Arc::clone(&rig.fetching), Arc::clone(&reading));
    assert!(serving(&format!("crypto+{BASE}v1.m3u8"), &[]).is_none());
    assert!(rig.asked().is_empty());
}

#[test]
fn it_serves_the_maps_and_keys_its_playlists_name_as_ffmpeg_asks_for_them() {
    let rig = Rig::new([10_000, 5000], 1);
    let text = ranges("r.mp4", 5000).replace(
        "#EXTINF:6,\n#EXT-X-BYTERANGE:5000@0\n",
        "#EXT-X-MAP:URI=\"v0/0.ts\",BYTERANGE=\"100@50\"\n\
         #EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\"\n#EXTINF:6,\n#EXT-X-BYTERANGE:5000@0\n",
    );
    let reading = Arc::new(Mutex::new(Reading::new(
        1,
        vec![listed("v1.m3u8", &text, 0)],
        true,
    )));
    let read = |served: ffmpeg_safe::Served| {
        let mut read = Vec::new();
        let mut reader = served.reader;
        reader.read_to_end(&mut read).unwrap();
        (served.at, read)
    };
    let map = [
        ("offset", "50".to_owned()),
        ("end_offset", "150".to_owned()),
    ];
    let served = rig.served(&reading, "v0/0.ts", &map).expect("the map");
    assert_eq!(read(served), (50, bytes(0, 150)[50..].to_vec()));
    let served = rig.served(&reading, "key.bin", &[]).expect("the key");
    assert_eq!(read(served), (0, bytes(9, 16)));
    assert_eq!(
        rig.asked(),
        [
            (format!("{BASE}v0/0.ts"), Some((50, 150))),
            (format!("{BASE}key.bin"), None)
        ]
    );
    // A segment of the file starts at its byte, where FFmpeg seeks to.
    let segment = [
        ("offset", "5000".to_owned()),
        ("end_offset", "10000".to_owned()),
    ];
    let served = rig.served(&reading, "r.mp4", &segment).expect("a segment");
    assert_eq!(read(served), (5000, bytes(1, 5000)));
}

#[test]
fn a_map_that_will_not_come_fails_its_read_and_ffmpeg_opens_it_not() {
    let rig = Rig::new([10_000, 5000], 1);
    let text = listing("v1", 6.0).replace("#EXTINF", "#EXT-X-MAP:URI=\"gone.mp4\"\n#EXTINF");
    let reading = Arc::new(Mutex::new(Reading::new(
        1,
        vec![listed("v1.m3u8", &text, 0)],
        true,
    )));
    let mut reader = rig
        .open(&reading, "gone.mp4", &[])
        .expect("served, not left to FFmpeg");
    assert!(reader.read_to_end(&mut Vec::new()).is_err());
    assert_eq!(rig.asked(), [(format!("{BASE}gone.mp4"), None)]);
}

/// A file of this test's own, in a folder named with a space, holding
/// `bytes`, and its address.
fn on_disk(name: &str, bytes: &[u8]) -> String {
    let folder = crate::testing::test_folder(&format!("files {name}"));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("segment 1.ts");
    std::fs::write(&path, bytes).unwrap();
    Url::from_file_path(path).unwrap().to_string()
}

/// All `link` reads.
fn read_link(mut link: Box<dyn Link>) -> Vec<u8> {
    let mut read = Vec::new();
    let mut buffer = [0; 1000];
    loop {
        match link.read(&mut buffer).unwrap() {
            0 => return read,
            n => read.extend_from_slice(&buffer[..n]),
        }
    }
}

#[test]
fn a_file_on_disk_is_read_from_the_byte_ffmpeg_asks_for() {
    let url = on_disk("ranges", &bytes(3, 5000));
    assert!(url.contains("%20"), "{url}");
    let stop: Stop = Arc::new(|| false);
    let whole = Files.connect(&url, &[], Arc::clone(&stop)).unwrap();
    assert_eq!(whole.size(), Some(5000));
    assert_eq!(read_link(whole), bytes(3, 5000));
    let options = [("offset".to_owned(), "1200".to_owned())];
    let rest = Files.connect(&url, &options, Arc::clone(&stop)).unwrap();
    assert_eq!(rest.size(), Some(3800));
    assert_eq!(read_link(rest), bytes(3, 5000)[1200..]);
    let fetched = Files.fetch(&url, 5000, Arc::clone(&stop)).unwrap().unwrap();
    assert_eq!(
        (fetched.body, fetched.location),
        (bytes(3, 5000), url.clone())
    );
    assert!(
        Files.fetch(&url, 4999, stop).unwrap().is_none(),
        "longer than asked"
    );
}

#[test]
fn files_on_disk_reach_nothing_else() {
    let url = on_disk("nothing else", &bytes(0, 100));
    let stop: Stop = Arc::new(|| false);
    for elsewhere in ["http://127.0.0.1:9/segment.ts", "data:,abc", "segment.ts"] {
        let refused = Files
            .connect(elsewhere, &[], Arc::clone(&stop))
            .err()
            .map(|err| err.kind());
        assert_eq!(refused, Some(io::ErrorKind::InvalidInput), "{elsewhere}");
        assert!(
            Files.fetch(elsewhere, 100, Arc::clone(&stop)).is_err(),
            "{elsewhere}"
        );
    }
    let gone = url.replace("segment%201.ts", "gone.ts");
    let missing = Files
        .connect(&gone, &[], Arc::clone(&stop))
        .err()
        .map(|err| err.kind());
    assert_eq!(missing, Some(io::ErrorKind::NotFound));
    let part = [("offset".to_owned(), "16".to_owned())];
    let encrypted = Files
        .connect(&format!("crypto+{url}"), &part, stop)
        .err()
        .map(|err| err.kind());
    assert_eq!(
        encrypted,
        Some(io::ErrorKind::Unsupported),
        "a part of a file encrypted"
    );
}

/// Names a folder may have: on Linux any bytes, where macOS's own disks
/// refuse one that isn't UTF-8.
fn folder_names() -> Vec<&'static OsStr> {
    let mut names = vec![OsStr::new("films"), OsStr::new("films \u{e9}")];
    if cfg!(target_os = "linux") {
        names.push(OsStr::from_bytes(b"films\xff"));
    }
    names
}

/// The encrypted file at `path`, as an HLS playlist on disk reaches it.
fn connect_encrypted(path: PathBuf) -> io::Result<Box<dyn Link>> {
    let url = format!("crypto+{}", Url::from_file_path(path).unwrap());
    let options = KEY.map(|(name, value)| (name.to_owned(), value.to_owned()));
    Files.connect(&url, &options, Arc::new(|| false))
}

#[test]
fn an_encrypted_file_on_disk_is_decrypted_whatever_its_folder_is_called() {
    let (encrypted, plain) = encrypted();
    for name in folder_names() {
        let folder = test_folder("files encrypted").join(name);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("segment.ts"), &encrypted).unwrap();
        let link = connect_encrypted(folder.join("segment.ts")).unwrap();
        assert_eq!(read_link(link), plain, "{name:?}");
    }
}

/// The disk says there's none, asked by that name, on macOS too.
#[test]
fn an_encrypted_file_that_isnt_there_is_not_found_whatever_its_folder_is_called() {
    let folder = test_folder("files encrypted gone");
    std::fs::create_dir_all(folder.join("films")).unwrap();
    let there = folder.join("films/segment.ts");
    std::fs::write(&there, encrypted().0).unwrap();
    for name in ["films gone".as_bytes(), b"films\xff"] {
        let gone = folder.join(OsStr::from_bytes(name)).join("segment.ts");
        let missing = connect_encrypted(gone).err().map(|err| err.kind());
        assert_eq!(missing, Some(io::ErrorKind::NotFound), "{name:?}");
    }
    // Nor is one opened by what comes before a zero in its name.
    let mut cut = there.into_os_string();
    cut.push("\0.ts");
    assert!(connect_encrypted(cut.into()).is_err());
}

/// The HLS of `stream_media`'s stream, its segments encrypted.
fn encrypted_hls() -> PathBuf {
    const HLS: &[&str] = &["-c", "copy", "-f", "hls", "-hls_time", "1"];
    const VOD: &[&str] = &["-hls_list_size", "0", "-hls_playlist_type", "vod"];
    let stream = stream_media().join("stream.ts");
    let recipe = format!("{HLS:?} {VOD:?}");
    made_in(&media_folder(), "hls-encrypted", &recipe, |hls| {
        let make = || -> io::Result<bool> {
            std::fs::create_dir(hls)?;
            // Of a media file's extension, or FFmpeg refuses it.
            let key = hls.join("key.ts");
            std::fs::write(&key, bytes(5, 16))?;
            let told = hls.join("key.txt");
            std::fs::write(&told, format!("key.ts\n{}\n", key.display()))?;
            let status = crate::testing::ffmpeg()
                .args(["-hide_banner", "-loglevel", "error", "-i"])
                .arg(&stream)
                .args(HLS)
                .args(VOD)
                .arg("-hls_key_info_file")
                .arg(told)
                .arg("-hls_segment_filename")
                .arg(hls.join("segment%d.ts"))
                .arg(hls.join("vod.m3u8"))
                .status()?;
            Ok(status.success())
        };
        match make() {
            Ok(true) => Ok(()),
            Ok(false) => Err("ffmpeg couldn't make the encrypted HLS".into()),
            Err(err) => Err(err.to_string()),
        }
    })
}

/// Each segment decrypted with the key beside it, as much is read as of
/// the same playlist not encrypted.
#[test]
fn an_encrypted_playlist_on_disk_plays_whatever_its_folder_is_called() {
    let packets = |list: PathBuf| {
        let mut input = open_input(&Source::File(list), &Certificates::default(), None, || {
            false
        })
        .unwrap();
        input.packets().count()
    };
    let all = packets(stream_media().join("hls/vod.m3u8"));
    assert!(all > 0);
    let made = encrypted_hls();
    let text = std::fs::read_to_string(made.join("vod.m3u8")).unwrap();
    assert!(text.contains("#EXT-X-KEY:METHOD=AES-128"), "{text}");
    for name in folder_names() {
        let folder = test_folder("hls encrypted").join(name);
        std::fs::create_dir_all(&folder).unwrap();
        for entry in std::fs::read_dir(&made).unwrap().flatten() {
            std::fs::copy(entry.path(), folder.join(entry.file_name())).unwrap();
        }
        assert_eq!(packets(folder.join("vod.m3u8")), all, "{name:?}");
    }
}

#[test]
fn a_segment_that_will_not_come_fails_its_read() {
    let rig = Rig::new([10_000, 5000], 1);
    let text = listing("v1", 6.0).replace("v1/1.ts", "gone.ts");
    let lists = vec![listed("v1.m3u8", &text, 0)];
    let reading = Arc::new(Mutex::new(Reading::new(1, lists, true)));
    let err = rig.read(&reading, "gone.ts").unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::NotFound);
}

#[test]
fn told_to_stop_its_fetches_give_up() {
    let rig = Rig::new([10_000, 5000], 1);
    let reading = rig.reading(1, 0, None, false);
    rig.stopped.store(true, Ordering::Relaxed);
    assert!(rig.read(&reading, "v1/0.ts").is_err());
    assert!(rig.asked().is_empty(), "not even asked for");
}

/// All `link` brings.
fn read_all(link: &mut dyn Link) -> Vec<u8> {
    let mut read = Vec::new();
    let mut piece = [0; 4096];
    loop {
        match link.read(&mut piece).unwrap() {
            0 => return read,
            count => read.extend_from_slice(&piece[..count]),
        }
    }
}

#[test]
fn over_ffmpeg_it_fetches_a_file_and_its_size() {
    let dir = folder("ffmpeg");
    std::fs::write(dir.join("whole.ts"), bytes(0, 30_000)).unwrap();
    let address = http::serve(dir, None);
    let url = format!("http://{address}/whole.ts");
    let mut link = Ffmpeg::default()
        .connect(&url, &[], Arc::new(|| false))
        .unwrap();
    assert_eq!(link.size(), Some(30_000));
    assert!(read_all(link.as_mut()) == bytes(0, 30_000));
}

#[test]
fn over_ffmpeg_it_fetches_from_where_it_is_told() {
    let dir = folder("ffmpeg-offset");
    std::fs::write(dir.join("whole.ts"), bytes(0, 30_000)).unwrap();
    let address = http::serve(dir, None);
    let options = [("offset", "1000"), ("end_offset", "21000")]
        .map(|(key, value)| (key.to_owned(), value.to_owned()));
    let url = format!("http://{address}/whole.ts");
    let mut link = Ffmpeg::default()
        .connect(&url, &options, Arc::new(|| false))
        .unwrap();
    let read = read_all(link.as_mut());
    assert!(read[..20_000] == bytes(0, 30_000)[1000..21_000]);
}

#[test]
fn over_ffmpeg_told_to_stop_it_connects_to_nothing() {
    let dir = folder("ffmpeg-stop");
    std::fs::write(dir.join("whole.ts"), bytes(0, 30_000)).unwrap();
    let address = http::serve(dir, None);
    let url = format!("http://{address}/whole.ts");
    assert!(
        Ffmpeg::default()
            .connect(&url, &[], Arc::new(|| true))
            .is_err()
    );
}

#[test]
fn over_ffmpeg_a_segment_that_is_not_there_fails_to_connect() {
    let address = http::serve(folder("missing"), None);
    let stop: Stop = Arc::new(|| false);
    let url = format!("http://{address}/gone.ts");
    assert!(Ffmpeg::default().connect(&url, &[], stop).is_err());
}
