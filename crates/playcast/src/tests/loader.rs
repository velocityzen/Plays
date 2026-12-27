use std::time::{Duration, Instant};

use super::*;
use crate::speed::Speed;
use crate::testing::{Answer, Decoder, Film, Served};

/// How long each segment of the streams served lasts, and how many there
/// are.
const SEGMENT: f64 = 2.0;
const SEGMENTS: usize = 120;

/// The versions served, by their bandwidth, as the stream server lists
/// them: the cast's own, the heaviest, first, at `video.m3u8`, then
/// lighter ones under their numbers.
const VERSIONS: [(u64, &str); 3] = [(6_000_000, ""), (2_500_000, "1/"), (1_000_000, "2/")];

/// A stream served as the stream server serves one: its master playlist,
/// each version's media playlist of fMP4 segments as big as its bandwidth
/// says, its init segment, and its subtitles' playlist and cues.
fn stream() -> Served {
    let served = Served::start();
    let mut master = String::from(
        "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-INDEPENDENT-SEGMENTS\n\
         #EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"subs\",NAME=\"English\",LANGUAGE=\"en\",\
         DEFAULT=YES,AUTOSELECT=YES,FORCED=NO,URI=\"subs.m3u8\"\n",
    );
    for (bandwidth, folder) in VERSIONS {
        master.push_str(&format!(
            "#EXT-X-STREAM-INF:BANDWIDTH={bandwidth},CODECS=\"avc1.640028,mp4a.40.2\",\
             RESOLUTION=1920x1080,FRAME-RATE=24.000,SUBTITLES=\"subs\",CLOSED-CAPTIONS=NONE\n\
             {folder}video.m3u8\n"
        ));
        let playlist = media_playlist(Some("init.mp4"), "m4s");
        served.answer(&format!("{folder}video.m3u8"), Answer::playlist(&playlist));
        served.answer(&format!("{folder}init.mp4"), Answer::media(1_000));
        let segment_of = Answer::media((bandwidth as f64 * SEGMENT / 8.0) as usize);
        for segment in 0..SEGMENTS {
            served.answer(&format!("{folder}{segment}.m4s"), segment_of.clone());
        }
    }
    served.answer("master.m3u8", Answer::playlist(&master));
    let mut subtitles = media_playlist(None, "vtt");
    subtitles = subtitles.replace("\n0.vtt", "\ns0.vtt");
    for segment in 1..SEGMENTS {
        subtitles = subtitles.replace(&format!("\n{segment}.vtt"), &format!("\ns{segment}.vtt"));
    }
    served.answer("subs.m3u8", Answer::playlist(&subtitles));
    for segment in 0..SEGMENTS {
        served.answer(&format!("s{segment}.vtt"), Answer::playlist("WEBVTT\n"));
    }
    served
}

/// A VOD playlist of `SEGMENTS` segments, named by their number and
/// `extension`, after `init` if it's given.
fn media_playlist(init: Option<&str>, extension: &str) -> String {
    let mut playlist = String::from(
        "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:0\n\
         #EXT-X-PLAYLIST-TYPE:VOD\n",
    );
    if let Some(init) = init {
        playlist.push_str(&format!(
            "#EXT-X-INDEPENDENT-SEGMENTS\n#EXT-X-MAP:URI=\"{init}\"\n"
        ));
    }
    for segment in 0..SEGMENTS {
        playlist.push_str(&format!("#EXTINF:{SEGMENT:.3},\n{segment}.{extension}\n"));
    }
    playlist.push_str("#EXT-X-ENDLIST\n");
    playlist
}

/// A loader of `path` on `served`, played from `start` at `rate` through
/// a network of `speed`, turned at a time of the test's own.
struct Run {
    loader: Loader,
    now: Instant,
}

impl Run {
    fn new(served: &Served, path: &str, start: Start, rate: f64, speed: Speed) -> Self {
        Self::told(served, path, start, rate, None, speed)
    }

    /// As `new`, told how long it lasts.
    fn told(
        served: &Served,
        path: &str,
        start: Start,
        rate: f64,
        duration: Option<f64>,
        speed: Speed,
    ) -> Self {
        let now = Instant::now();
        let set = Set { speed, cut: false };
        let loader = Loader::new(
            Client::default(),
            served.url(path),
            start,
            rate,
            duration,
            set,
            now,
        );
        Self { loader, now }
    }

    /// Take its turns for `seconds` of its time.
    fn go(&mut self, seconds: f64) {
        let until = self.now + Duration::from_secs_f64(seconds);
        for _ in 0..1_000_000 {
            match self.loader.turn(self.now) {
                Next::Now => {}
                Next::At(at) if at <= until => self.now = self.now.max(at),
                Next::At(_) | Next::Told => {
                    self.now = until;
                    return;
                }
            }
        }
        panic!("it took a million turns in {seconds} s");
    }

    /// Take its turns till `done` holds of what it does, for 10 minutes of
    /// its time at most: how long it took.
    fn until(&mut self, mut done: impl FnMut(&Playback, Instant) -> bool) -> f64 {
        let from = self.now;
        for _ in 0..1_000_000 {
            if done(&self.loader.playback(), self.now) {
                return (self.now - from).as_secs_f64();
            }
            match self.loader.turn(self.now) {
                Next::Now => {}
                Next::At(at) if at <= from + Duration::from_secs(600) => {
                    self.now = self.now.max(at)
                }
                next => panic!(
                    "not done in 10 minutes, at {next:?}: {:?}",
                    self.loader.playback()
                ),
            }
        }
        panic!("it took a million turns: {:?}", self.loader.playback());
    }

    fn playback(&self) -> Playback {
        self.loader.playback()
    }

    fn network(&mut self, speed: Speed, cut: bool) {
        self.loader.set_network(self.now, Set { speed, cut });
    }
}

/// The version, by its folder in `VERSIONS`, of each segment fetched, in
/// turn.
fn segments_fetched(served: &Served) -> Vec<String> {
    served
        .asked()
        .into_iter()
        .filter(|(path, _)| path.ends_with(".m4s"))
        .map(|(path, _)| {
            let path = &path[1..];
            path[..path.rfind('/').map_or(0, |at| at + 1)].to_owned()
        })
        .collect()
}

/// The number of the segment at `path`.
fn segment_number(path: &str) -> usize {
    let name = &path[path.rfind('/').unwrap() + 1..];
    name.trim_end_matches(".m4s").parse().unwrap()
}

fn mbit(megabits: f64) -> Speed {
    Speed::Limited(megabits * 1e6)
}

/// Where the master playlists of the tests below are.
fn base() -> Url {
    Url::parse("http://192.0.2.1:8080/cast/7/master.m3u8").unwrap()
}

/// A master playlist as the stream server writes one: the cast's own
/// version first, then a lighter one, with subtitles, after sound of its
/// own.
const MASTER: &str = "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-INDEPENDENT-SEGMENTS\n\
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"aud\",NAME=\"English\",URI=\"sound.m3u8\"\n\
#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"subs\",NAME=\"English, SDH\",LANGUAGE=\"en\",\
DEFAULT=YES,AUTOSELECT=YES,FORCED=NO,URI=\"subs.m3u8\"\n\
#EXT-X-STREAM-INF:BANDWIDTH=24000000,CODECS=\"hvc1.2.4.L153.B0,ec-3\",\
RESOLUTION=3840x2160,FRAME-RATE=23.976,VIDEO-RANGE=PQ,SUBTITLES=\"subs\",CLOSED-CAPTIONS=NONE\n\
video.m3u8\n\
#EXT-X-STREAM-INF:BANDWIDTH=6000000,CODECS=\"avc1.640028,mp4a.40.2\",\
RESOLUTION=1920x1080,FRAME-RATE=23.976,SUBTITLES=\"subs\",CLOSED-CAPTIONS=NONE\n\
1/video.m3u8\n";

#[test]
fn a_master_playlist_offers_its_versions_lightest_first_and_its_subtitles() {
    let master = Master::read(MASTER, &base()).unwrap();
    let [light, heavy] = &master.versions[..] else {
        panic!("{:?}", master.versions)
    };
    assert_eq!(
        *light,
        Version {
            url: Url::parse("http://192.0.2.1:8080/cast/7/1/video.m3u8").unwrap(),
            bandwidth: 6_000_000,
            codecs: Some("avc1.640028,mp4a.40.2".into()),
            resolution: Some((1920, 1080)),
            frame_rate: Some(23.976),
            range: None,
        }
    );
    assert_eq!(
        heavy.url.as_str(),
        "http://192.0.2.1:8080/cast/7/video.m3u8"
    );
    assert_eq!(heavy.range.as_deref(), Some("PQ"));
    assert_eq!(
        master.subtitles.as_ref().map(Url::as_str),
        Some("http://192.0.2.1:8080/cast/7/subs.m3u8")
    );
}

#[test]
fn a_master_playlist_a_device_cannot_pick_from_says_why() {
    let unread = |text: &str| match Master::read(text, &base()) {
        Ok(master) => panic!("read: {:?}", master.versions),
        Err(err) => err.to_string(),
    };
    let unsaid = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1000\na.m3u8\n\
        #EXT-X-STREAM-INF:CODECS=\"avc1\"\nb.m3u8\n";
    let why = unread(unsaid);
    assert!(why.contains("b.m3u8 says no bandwidth"), "{why}");
    assert!(unread("<html>not found</html>").contains("not"));
    assert!(unread("#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1000\n").contains("#EXT-X-STREAM-INF"));
}

#[test]
fn a_media_playlist_imports_what_its_master_defines_and_starts_with_its_map() {
    let master = "#EXTM3U\n#EXT-X-DEFINE:NAME=\"cdn\",VALUE=\"http://192.0.2.9/cast\"\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1000\nvideo.m3u8\n";
    let master = Master::read(master, &base()).unwrap();
    let text = "#EXTM3U\n#EXT-X-DEFINE:IMPORT=\"cdn\"\n#EXT-X-TARGETDURATION:6\n\
        #EXT-X-MAP:URI=\"{$cdn}/init.mp4\"\n#EXTINF:6.006,\n{$cdn}/0.m4s\n#EXTINF:4.5,\n{$cdn}/1.m4s\n";
    let url = &master.versions[0].url;
    let media = read_media(text, url, &master.variables).unwrap();
    assert_eq!(
        init_of(&media).map(Url::as_str),
        Some("http://192.0.2.9/cast/init.mp4")
    );
    assert_eq!(
        media.segments[1].url.as_str(),
        "http://192.0.2.9/cast/1.m4s"
    );
    assert_eq!(
        (target(&media), start_of(&media, 1), start_of(&media, 2)),
        (6.0, 6.006, 10.506)
    );
    let unread = read_media(text, url, &hls::Variables::default()).map(|_| ());
    assert!(
        matches!(unread, Err(Error::Unreadable(_))),
        "nothing to import"
    );
}

/// Playing, it fetches each segment where its master playlist defines,
/// in the folder its media playlist imports from it.
#[test]
fn it_fetches_segments_where_their_master_playlist_defines() {
    let served = stream();
    let master = "#EXTM3U\n#EXT-X-DEFINE:NAME=\"folder\",VALUE=\"2/\"\n\
                  #EXT-X-STREAM-INF:BANDWIDTH=1000000\nimported.m3u8\n";
    served.answer("defined.m3u8", Answer::playlist(master));
    let listed = media_playlist(Some("{$folder}init.mp4"), "m4s");
    let imported: String = (listed.lines())
        .map(|line| match line {
            "#EXTM3U" => "#EXTM3U\n#EXT-X-DEFINE:IMPORT=\"folder\"\n".to_owned(),
            segment if segment.ends_with(".m4s") => format!("{{$folder}}{segment}\n"),
            line => format!("{line}\n"),
        })
        .collect();
    served.answer("imported.m3u8", Answer::playlist(&imported));
    let mut run = Run::new(
        &served,
        "defined.m3u8",
        Start::Seconds(0.0),
        1.0,
        mbit(20.0),
    );
    run.go(10.0);
    assert_eq!(run.playback().failed.map(|failed| failed.to_string()), None);
    let mut folders = segments_fetched(&served);
    folders.dedup();
    assert_eq!(folders, [VERSIONS[2].1]);
}

#[test]
fn ranges_loaded_join_where_they_touch() {
    let mut ranges = Ranges::default();
    ranges.add(4.0, 6.0);
    ranges.add(0.0, 2.0);
    ranges.add(10.0, 12.0);
    assert_eq!(ranges.all(), [(0.0, 2.0), (4.0, 6.0), (10.0, 12.0)]);
    ranges.add(2.0, 4.0);
    assert_eq!(ranges.all(), [(0.0, 6.0), (10.0, 12.0)]);
    ranges.add(5.0, 11.0);
    assert_eq!(ranges.all(), [(0.0, 12.0)]);
    assert_eq!(ranges.end_from(3.0), 12.0);
    assert_eq!(ranges.end_from(12.0), 12.0);
    assert_eq!(ranges.end_from(13.0), 13.0);
}

/// It starts with the heaviest version within 1 Mbit/s, here the
/// lightest, and settles on the heaviest within 90% of the speed. At the
/// heaviest version, it keeps about 30 s ahead. At a lighter one, it waits
/// with less ahead, as BOLA says, rather than fill up on it.
#[test]
fn the_version_it_plays_goes_by_the_speed() {
    let served = stream();
    for (speed, settled) in [
        (mbit(1.2), 2),
        (mbit(5.0), 1),
        (mbit(20.0), 0),
        (Speed::Unlimited, 0),
    ] {
        let mut run = Run::new(&served, "master.m3u8", Start::Seconds(0.0), 1.0, speed);
        run.go(90.0);
        let playback = run.playback();
        let version = playback
            .version
            .map(|version| playback.versions[version].bandwidth);
        assert_eq!(version, Some(VERSIONS[settled].0), "{speed:?}");
        let ahead = playback.ahead(run.now);
        match settled {
            0 => assert!(
                (AHEAD..=AHEAD + SEGMENT).contains(&ahead),
                "{speed:?}: {ahead} s ahead"
            ),
            1 => assert!(
                (abr::BOLA_FROM..AHEAD - SEGMENT).contains(&ahead),
                "{speed:?}: {ahead} s ahead"
            ),
            // It keeps up, but slowly fills.
            _ => {}
        }
        assert!(!playback.empty(run.now), "{speed:?}");
    }
    let first = segments_fetched(&served)[0].clone();
    assert_eq!(first, VERSIONS[2].1, "the lightest first");
}

/// It starts at the heaviest version within 1 Mbit/s, which need not be
/// the lightest, and fetches nothing of the lightest.
#[test]
fn it_starts_at_the_heaviest_version_within_1_mbit() {
    let served = stream();
    let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=500000\n2/video.m3u8\n\
                  #EXT-X-STREAM-INF:BANDWIDTH=900000\n1/video.m3u8\n\
                  #EXT-X-STREAM-INF:BANDWIDTH=6000000\nvideo.m3u8\n";
    served.answer("three.m3u8", Answer::playlist(master));
    let mut run = Run::new(&served, "three.m3u8", Start::Seconds(0.0), 1.0, mbit(20.0));
    run.until(|_, _| !segments_fetched(&served).is_empty());
    assert_eq!(segments_fetched(&served)[0], VERSIONS[1].1);
    let lightest = format!("/{}", VERSIONS[2].1);
    assert!(
        !served
            .asked()
            .iter()
            .any(|(path, _)| path.starts_with(&lightest)),
        "{:?}",
        served.asked()
    );
}

/// Versions it can't pick between, as one of no bandwidth, play the first
/// and stay.
#[test]
fn versions_it_cannot_pick_between_play_the_first() {
    let served = stream();
    let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=0\n2/video.m3u8\n\
                  #EXT-X-STREAM-INF:BANDWIDTH=6000000\nvideo.m3u8\n";
    served.answer("odd.m3u8", Answer::playlist(master));
    let mut run = Run::new(&served, "odd.m3u8", Start::Seconds(0.0), 1.0, mbit(20.0));
    run.go(60.0);
    let playback = run.playback();
    assert_eq!(playback.version, Some(0));
    assert!(playback.ahead(run.now) >= AHEAD, "it plays on");
    let mut versions = segments_fetched(&served);
    versions.dedup();
    assert_eq!(versions, [VERSIONS[2].1]);
}

/// Once the speed drops below what plays, the segment under way comes too
/// slowly to play on with. Well before what's ahead runs low, it's
/// dropped and fetched again in the version the speed keeps up with, and
/// what's ahead never runs out.
#[test]
fn a_slow_segment_is_dropped_for_a_lighter_version_when_the_speed_drops() {
    let served = stream();
    let mut run = Run::new(&served, "master.m3u8", Start::Seconds(0.0), 1.0, mbit(20.0));
    run.go(60.0);
    assert_eq!(run.playback().version, Some(2), "the heaviest");
    run.network(mbit(1.5), false);
    let mut lowest_ahead = f64::MAX;
    run.until(|playback, now| {
        lowest_ahead = lowest_ahead.min(playback.ahead(now));
        playback.version == Some(0)
    });
    assert!(
        lowest_ahead > abr::BOLA_FROM,
        "{lowest_ahead} s ahead at the least"
    );
    let dropped: Vec<_> = run
        .playback()
        .fetches
        .iter()
        .filter(|fetched| fetched.failed.as_deref() == Some(DROPPED))
        .map(|fetched| fetched.name.clone())
        .collect();
    assert_eq!(dropped.len(), 1, "{dropped:?}");
    let until = run.now + Duration::from_secs(60);
    run.until(|playback, now| {
        lowest_ahead = lowest_ahead.min(playback.ahead(now));
        now >= until
    });
    assert!(lowest_ahead > 0.0, "{lowest_ahead} s ahead at the least");
    // The next segment fetched is the one dropped, in the lighter version.
    let segments: Vec<_> = served
        .asked()
        .into_iter()
        .map(|(path, _)| path)
        .filter(|path| path.ends_with(".m4s"))
        .collect();
    let at = segments.iter().position(|path| path[1..] == dropped[0]);
    let again = format!("/{}{}", VERSIONS[2].1, dropped[0]);
    assert_eq!(
        at.and_then(|at| segments.get(at + 1)),
        Some(&again),
        "{segments:?}"
    );
}

/// A seek doesn't move it to another version by itself: with nothing
/// ahead, the first segment after it is asked in the version it played,
/// as dash.js waits for 2 segments before it caps the version by what is
/// ahead.
#[test]
fn after_a_seek_it_asks_in_the_version_it_played() {
    let served = stream();
    let mut run = Run::new(&served, "master.m3u8", Start::Seconds(0.0), 1.0, mbit(20.0));
    run.go(60.0);
    assert_eq!(run.playback().version, Some(2), "the heaviest");
    let before = served.asked().len();
    run.loader.seek(run.now, 150.0);
    run.until(|playback, now| playback.ahead(now) >= SEGMENT);
    let first = served.asked()[before..]
        .iter()
        .map(|(path, _)| path.clone())
        .find(|path| path.ends_with(".m4s"));
    assert_eq!(first.as_deref(), Some("/75.m4s"));
}

/// Once the speed rises, it moves up as the throughput's estimate does,
/// which rises slowly: through the middle version to the heaviest.
#[test]
fn it_moves_up_when_the_speed_rises() {
    let served = stream();
    let mut run = Run::new(&served, "master.m3u8", Start::Seconds(0.0), 1.0, mbit(1.2));
    run.go(60.0);
    assert_eq!(
        run.playback().version,
        Some(0),
        "the lightest, as listed by bandwidth"
    );
    run.network(mbit(20.0), false);
    run.go(60.0);
    assert_eq!(run.playback().version, Some(2));
    let mut versions = segments_fetched(&served);
    versions.dedup();
    assert_eq!(versions, [VERSIONS[2].1, VERSIONS[1].1, VERSIONS[0].1]);
    // Each version's init segment comes before its segments.
    let asked: Vec<_> = served.asked().into_iter().map(|(path, _)| path).collect();
    for (_, folder) in VERSIONS {
        let of_it = |path: &String| {
            path[1..]
                .strip_prefix(folder)
                .is_some_and(|name| !name.contains('/'))
        };
        let init = asked
            .iter()
            .position(|path| of_it(path) && path.ends_with("/init.mp4"));
        let first = asked
            .iter()
            .position(|path| of_it(path) && path.ends_with(".m4s"));
        assert!(
            init.zip(first).is_some_and(|(init, first)| init < first),
            "{folder}: {asked:?}"
        );
    }
}

/// Moved to a version whose playlist it hasn't read, it says how long
/// what plays lasts by the playlist it read last, as a device keeps its
/// item's duration between versions: a sender told none takes it as the
/// end.
#[test]
fn it_keeps_how_long_it_is_while_it_reads_another_versions_playlist() {
    let served = stream();
    let whole = SEGMENTS as f64 * SEGMENT;
    let mut run = Run::new(&served, "master.m3u8", Start::Seconds(0.0), 1.0, mbit(20.0));
    assert_eq!(run.playback().duration, None, "none before a playlist");
    run.go(60.0);
    assert_eq!(run.playback().version, Some(2), "the heaviest");
    let middle = format!("/{}video.m3u8", VERSIONS[1].1);
    assert!(
        !served.asked().iter().any(|(path, _)| *path == middle),
        "the middle version's playlist isn't read yet: {:?}",
        served.asked()
    );
    run.network(mbit(5.0), false);
    let mut lost = None;
    run.until(|playback, _| {
        if playback.duration != Some(whole) {
            lost.get_or_insert((playback.version, playback.duration));
        }
        playback.fetches.iter().any(|fetched| {
            fetched.version == Some(1) && fetched.name.ends_with(".m4s") && fetched.failed.is_none()
        })
    });
    assert_eq!(lost, None, "the version it fetched, and how long it said");
}

/// Where the playlist of the version it moves to fails, it says why, and
/// still how long what plays lasts.
#[test]
fn a_version_whose_playlist_fails_says_why_and_how_long_it_is() {
    let served = stream();
    served.answer(&format!("{}video.m3u8", VERSIONS[1].1), Answer::status(404));
    let mut run = Run::new(&served, "master.m3u8", Start::Seconds(0.0), 1.0, mbit(20.0));
    run.go(60.0);
    assert_eq!(run.playback().version, Some(2), "the heaviest");
    run.network(mbit(5.0), false);
    run.until(|playback, _| playback.failed.is_some());
    let playback = run.playback();
    assert_eq!(
        playback.failed.map(|failed| failed.to_string()).as_deref(),
        Some("video.m3u8: HTTP 404")
    );
    assert_eq!(playback.version, Some(1));
    assert_eq!(playback.duration, Some(SEGMENTS as f64 * SEGMENT));
}

/// With the network cut, nothing more comes: it plays what it has, and
/// then says its buffer is empty, till the network's back.
#[test]
fn a_cut_network_empties_the_buffer_and_says_so() {
    let served = stream();
    let mut run = Run::new(&served, "master.m3u8", Start::Seconds(0.0), 1.0, mbit(20.0));
    run.until(|playback, now| playback.ahead(now) >= AHEAD);
    let asked = served.asked().len();
    run.network(mbit(20.0), true);
    let loaded = run.playback().loaded;
    let took = run.until(|playback, now| playback.empty(now));
    assert!(
        (AHEAD - 1.0..=AHEAD + SEGMENT + 1.0).contains(&took),
        "empty after {took} s"
    );
    let position = run.playback().position(run.now);
    run.go(30.0);
    let playback = run.playback();
    assert!(playback.empty(run.now));
    assert!(playback.playhead.waiting, "it waits for more");
    assert!(!playback.likely_to_keep_up(run.now));
    assert_eq!(playback.loaded, loaded, "nothing came");
    assert_eq!(
        playback.position(run.now),
        position,
        "where what's loaded ends"
    );
    assert_eq!(position, loaded.end_from(0.0));
    assert!(
        served.asked().len() <= asked + 1,
        "at most the fetch it was on"
    );

    run.network(mbit(20.0), false);
    run.until(|playback, _| !playback.playhead.waiting);
    assert!(
        run.playback().ahead(run.now) >= ENOUGH,
        "plays on with enough"
    );
    run.until(|playback, now| !playback.empty(now) && playback.position(now) > position + 1.0);
    run.until(|playback, now| playback.likely_to_keep_up(now));
}

/// It waits at the start till enough is loaded, and stays where it is
/// meanwhile: a file that comes slower than it plays plays on only once
/// it has enough.
#[test]
fn it_waits_where_it_is_till_enough_is_loaded() {
    let served = Served::start();
    // 100 s of 100 kB a second, through 50 kB a second.
    served.answer("film.mp4", Answer::media(10_000_000));
    let mut run = Run::told(
        &served,
        "film.mp4",
        Start::Seconds(5.0),
        1.0,
        Some(100.0),
        mbit(0.4),
    );
    let took = run.until(|playback, _| !playback.playhead.waiting);
    // As it stopped waiting.
    let playhead = run.playback().playhead;
    assert_eq!(playhead.position, 5.0, "where it was told");
    assert!(run.playback().loaded.end_from(5.0) - 5.0 >= ENOUGH);
    assert!(took >= ENOUGH * 2.0 - 0.5, "at half its speed: {took} s");
}

/// A seek plays from where it goes, fetching from the segment there; a
/// seek back to what's loaded fetches none of it again.
#[test]
fn a_seek_fetches_from_where_it_goes() {
    let served = stream();
    let mut run = Run::new(
        &served,
        "master.m3u8",
        Start::Seconds(0.0),
        1.0,
        Speed::Unlimited,
    );
    run.until(|playback, now| playback.ahead(now) >= AHEAD);
    let before = served.asked().len();
    run.loader.seek(run.now, 61.0);
    run.until(|playback, now| playback.ahead(now) >= AHEAD);
    let playback = run.playback();
    assert!((playback.position(run.now) - 61.0).abs() < 0.01);
    let after_seek: Vec<_> = served.asked()[before..]
        .iter()
        .filter(|(path, _)| path.ends_with(".m4s"))
        .map(|(path, _)| segment_number(path))
        .collect();
    assert_eq!(after_seek.first(), Some(&30), "from the segment at 60 s");
    assert!(after_seek.iter().all(|&number| number >= 30));
    let asked = served.asked().len();
    let loaded_to = run.playback().loaded.end_from(0.0);
    run.loader.seek(run.now, 4.0);
    run.until(|playback, now| playback.ahead(now) >= AHEAD);
    let fetched_again = served.asked()[asked..]
        .iter()
        .filter(|(path, _)| path.ends_with(".m4s"))
        .filter(|(path, _)| (segment_number(path) as f64) * SEGMENT < loaded_to - 0.1)
        .count();
    assert_eq!(fetched_again, 0, "what's loaded isn't fetched again");
    assert!(!run.playback().empty(run.now));

    // Past the end, it's at the end.
    run.loader.seek(run.now, 10_000.0);
    let length = SEGMENT * SEGMENTS as f64;
    assert_eq!(run.playback().playhead.position, length);
    run.until(|playback, _| playback.to_end);
}

/// A seek lets go of the segment under way, for where it goes.
#[test]
fn a_seek_lets_go_of_the_segment_under_way() {
    let served = stream();
    let mut run = Run::new(&served, "master.m3u8", Start::Seconds(0.0), 1.0, mbit(2.0));
    run.until(|playback, _| {
        playback
            .fetching
            .as_ref()
            .is_some_and(|(name, bytes)| name.ends_with(".m4s") && *bytes > 0)
    });
    let (under_way, _) = run.playback().fetching.unwrap();
    let before = served.asked().len();
    run.loader.seek(run.now, 101.0);
    run.until(|playback, now| playback.ahead(now) >= ENOUGH);
    let playback = run.playback();
    assert!(
        !playback
            .fetches
            .iter()
            .any(|fetched| fetched.name == under_way),
        "{under_way} let go"
    );
    let first = served.asked()[before..]
        .iter()
        .find(|(path, _)| path.ends_with(".m4s"))
        .map(|(path, _)| segment_number(path));
    assert_eq!(first, Some(50));
}

/// Paused, it stays where it is, and fetches as far ahead as it keeps.
#[test]
fn paused_it_stays_and_fetches_ahead() {
    let served = stream();
    let mut run = Run::new(
        &served,
        "master.m3u8",
        Start::Seconds(10.0),
        0.0,
        Speed::Unlimited,
    );
    run.go(60.0);
    let playback = run.playback();
    assert_eq!(playback.position(run.now), 10.0);
    assert!(playback.ready());
    let ahead = playback.ahead(run.now);
    assert!((AHEAD..=AHEAD + SEGMENT).contains(&ahead), "{ahead}");
    run.loader.set_rate(run.now, 1.0);
    run.go(5.0);
    assert!((run.playback().position(run.now) - 15.0).abs() < 0.01);
}

/// Told to start at a share of it, as an Apple TV 3 is, it starts there
/// once it knows how long it is.
#[test]
fn a_share_to_start_at_is_of_how_long_it_is() {
    let served = stream();
    let mut run = Run::new(
        &served,
        "master.m3u8",
        Start::Share(0.5),
        1.0,
        Speed::Unlimited,
    );
    run.until(|playback, _| playback.ready());
    let playback = run.playback();
    assert_eq!(playback.duration, Some(SEGMENT * SEGMENTS as f64));
    assert_eq!(playback.playhead.position, 120.0);
    let first = served
        .asked()
        .into_iter()
        .find(|(path, _)| path.ends_with(".m4s"));
    assert_eq!(first.map(|(path, _)| path).as_deref(), Some("/2/60.m4s"));
}

/// It reads the subtitles' playlist, and fetches the cues of what it
/// loads.
#[test]
fn it_reads_the_subtitles_and_their_cues() {
    let served = stream();
    let mut run = Run::new(
        &served,
        "master.m3u8",
        Start::Seconds(0.0),
        1.0,
        Speed::Unlimited,
    );
    run.until(|playback, now| playback.ahead(now) >= AHEAD);
    run.go(1.0);
    let asked: Vec<_> = served.asked().into_iter().map(|(path, _)| path).collect();
    assert!(asked.contains(&"/subs.m3u8".to_owned()));
    let cues = asked.iter().filter(|path| path.ends_with(".vtt")).count();
    assert!((15..=17).contains(&cues), "{cues} cues for 30 s");
}

/// A media playlist told to play is its one version.
#[test]
fn a_media_playlist_plays_as_its_one_version() {
    let served = stream();
    let mut run = Run::new(
        &served,
        "1/video.m3u8",
        Start::Seconds(0.0),
        1.0,
        Speed::Unlimited,
    );
    run.until(|playback, now| playback.ahead(now) >= AHEAD);
    let playback = run.playback();
    assert_eq!(playback.versions.len(), 1);
    let asked: Vec<_> = served.asked().into_iter().map(|(path, _)| path).collect();
    assert_eq!(asked[..3], ["/1/video.m3u8", "/1/init.mp4", "/1/0.m4s"]);
    assert!(
        segments_fetched(&served)
            .iter()
            .all(|folder| folder == "1/")
    );
}

/// A live window of `count` segments of 2 s from `first`, as the stream
/// server lists one, and ended or not.
fn window(first: u64, count: u64, ended: bool) -> String {
    let mut playlist = format!(
        "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:{first}\n\
         #EXT-X-INDEPENDENT-SEGMENTS\n#EXT-X-MAP:URI=\"init.mp4\"\n"
    );
    for sequence in first..first + count {
        playlist.push_str(&format!("#EXTINF:2.000,\n{sequence}.m4s\n"));
    }
    if ended {
        playlist.push_str("#EXT-X-ENDLIST\n");
    }
    playlist
}

/// A live window that moves on keeps its segments' times: what's loaded
/// stays where it was, what's new comes after it, and what it has isn't
/// fetched again. A window past a segment missed leaves a target for it.
#[test]
fn a_live_window_keeps_its_times_as_it_moves_on() {
    let served = Served::start();
    served.answer("live/video.m3u8", Answer::playlist(&window(10, 5, false)));
    served.answer("live/init.mp4", Answer::media(1_000));
    for sequence in 10..20 {
        served.answer(&format!("live/{sequence}.m4s"), Answer::media(50_000));
    }
    let mut run = Run::new(
        &served,
        "live/video.m3u8",
        Start::Seconds(0.0),
        1.0,
        Speed::Unlimited,
    );
    run.until(|playback, _| playback.loaded.end_from(0.0) >= 10.0);
    assert_eq!(run.playback().duration, Some(10.0));
    assert!(!run.playback().to_end);

    served.answer("live/video.m3u8", Answer::playlist(&window(13, 5, false)));
    run.until(|playback, _| playback.loaded.end_from(0.0) >= 16.0);
    let playback = run.playback();
    assert_eq!(playback.loaded.all(), [(0.0, 16.0)]);
    assert_eq!(playback.duration, Some(16.0));
    let segments: Vec<_> = served
        .asked()
        .into_iter()
        .map(|(path, _)| path)
        .filter(|path| path.ends_with(".m4s"))
        .collect();
    let wanted: Vec<_> = (10..18).map(|at| format!("/live/{at}.m4s")).collect();
    assert_eq!(segments, wanted);

    served.answer("live/video.m3u8", Answer::playlist(&window(19, 1, true)));
    run.until(|playback, _| playback.loaded.all().len() == 2);
    let playback = run.playback();
    assert_eq!(playback.loaded.all(), [(0.0, 16.0), (18.0, 20.0)]);
    assert_eq!(playback.duration, Some(20.0));
}

/// A seek in a live window that moved on goes to the segment there.
#[test]
fn a_seek_in_a_live_window_goes_by_its_times() {
    let served = Served::start();
    served.answer("live/video.m3u8", Answer::playlist(&window(10, 5, false)));
    served.answer("live/init.mp4", Answer::media(1_000));
    for sequence in 10..25 {
        served.answer(&format!("live/{sequence}.m4s"), Answer::media(50_000));
    }
    let mut run = Run::new(
        &served,
        "live/video.m3u8",
        Start::Seconds(0.0),
        0.0,
        Speed::Unlimited,
    );
    run.until(|playback, _| playback.loaded.end_from(0.0) >= 10.0);
    // Five segments missed: it's from 20 s.
    served.answer("live/video.m3u8", Answer::playlist(&window(20, 5, false)));
    run.until(|playback, _| playback.duration == Some(30.0));
    let before = served.asked().len();
    run.loader.seek(run.now, 27.0);
    run.until(|playback, now| playback.ahead(now) >= 1.0);
    let first = served.asked()[before..]
        .iter()
        .find(|(path, _)| path.ends_with(".m4s"))
        .map(|(path, _)| path.clone());
    assert_eq!(first.as_deref(), Some("/live/23.m4s"));
}

/// Subtitles whose playlist or a cue fails are left: what plays plays on,
/// and no more cues are fetched.
#[test]
fn subtitles_that_fail_are_left_and_it_plays_on() {
    let served = stream();
    served.answer("subs.m3u8", Answer::status(404));
    let mut run = Run::new(
        &served,
        "master.m3u8",
        Start::Seconds(0.0),
        1.0,
        Speed::Unlimited,
    );
    run.until(|playback, now| playback.ahead(now) >= AHEAD);
    let playback = run.playback();
    assert_eq!(playback.failed, None);
    let failed = playback
        .fetches
        .iter()
        .find(|fetched| fetched.name == "subs.m3u8")
        .and_then(|fetched| fetched.failed.clone());
    assert_eq!(failed.as_deref(), Some("HTTP 404"));
    let asked = |served: &Served, name: &str| {
        served
            .asked()
            .iter()
            .filter(|(path, _)| path == name)
            .count()
    };
    assert_eq!(asked(&served, "/subs.m3u8"), 1, "not fetched again");
    assert_eq!(asked(&served, "/s0.vtt"), 0);

    let served = stream();
    served.answer("s1.vtt", Answer::status(503));
    let mut run = Run::new(
        &served,
        "master.m3u8",
        Start::Seconds(0.0),
        1.0,
        Speed::Unlimited,
    );
    run.until(|playback, now| playback.ahead(now) >= AHEAD);
    assert_eq!(run.playback().failed, None);
    assert_eq!(asked(&served, "/s0.vtt"), 1);
    assert_eq!(asked(&served, "/s1.vtt"), 1, "not tried again");
    assert_eq!(asked(&served, "/s2.vtt"), 0, "none after");
}

/// An MPEG-TS stream's segments, with no init segment, are fetched in
/// order.
#[test]
fn mpeg_ts_segments_are_fetched_in_order() {
    let served = Served::start();
    let playlist = media_playlist(None, "ts");
    served.answer("ts/video.m3u8", Answer::playlist(&playlist));
    let segment = Answer {
        kind: "video/mp2t",
        ..Answer::media(250_000)
    };
    for at in 0..SEGMENTS {
        served.answer(&format!("ts/{at}.ts"), segment.clone());
    }
    let mut run = Run::new(
        &served,
        "ts/video.m3u8",
        Start::Seconds(0.0),
        1.0,
        Speed::Unlimited,
    );
    run.until(|playback, now| playback.ahead(now) >= AHEAD);
    let asked: Vec<_> = served.asked().into_iter().map(|(path, _)| path).collect();
    let wanted: Vec<_> = std::iter::once("/ts/video.m3u8".to_owned())
        .chain((0..asked.len() - 1).map(|at| format!("/ts/{at}.ts")))
        .collect();
    assert_eq!(asked, wanted);
    assert!(asked.len() > (AHEAD / SEGMENT) as usize);
    assert!(run.playback().ready());
}

/// A file is fetched a range at a time, as far ahead as it keeps; after a
/// seek, from where it goes.
#[test]
fn a_file_is_fetched_by_ranges_and_from_a_seek() {
    let served = Served::start();
    // 100 s of 100 kB a second: ranges of 4 s, 400 kB.
    served.answer("film.mp4", Answer::media(10_000_000));
    let mut run = Run::told(
        &served,
        "film.mp4",
        Start::Seconds(0.0),
        1.0,
        Some(100.0),
        Speed::Unlimited,
    );
    run.until(|playback, now| playback.ahead(now) >= AHEAD);
    let playback = run.playback();
    assert_eq!(playback.duration, Some(100.0));
    let asked = served.asked();
    assert_eq!(
        asked[0],
        ("/film.mp4".to_owned(), None),
        "first, to see what it is"
    );
    let ranges: Vec<_> = asked[1..]
        .iter()
        .map(|(_, range)| range.clone().unwrap())
        .collect();
    assert_eq!(ranges[0], "bytes=400000-799999");
    assert_eq!(ranges.len(), 7, "to 32 s: {ranges:?}");
    run.go(1.0);
    assert_eq!(served.asked().len(), 8, "no more while it has 30 s");
    let ahead = run.playback().ahead(run.now);
    assert!(ahead <= AHEAD + RANGE_SECONDS, "{ahead} s ahead");

    run.loader.seek(run.now, 60.0);
    run.until(|playback, now| playback.ahead(now) >= AHEAD);
    let asked = served.asked();
    let after: Vec<_> = asked[8..]
        .iter()
        .map(|(_, range)| range.clone().unwrap())
        .collect();
    assert_eq!(after[0], "bytes=6000000-6399999");
    assert!(run.playback().position(run.now) >= 60.0);

    // A range under way is let go of for where a seek goes.
    run.network(mbit(1.0), false);
    run.until(|playback, _| {
        playback
            .fetching
            .as_ref()
            .is_some_and(|(_, bytes)| *bytes > 0)
    });
    let (under_way, _) = run.playback().fetching.unwrap();
    let before = served.asked().len();
    run.loader.seek(run.now, 50.0);
    run.until(|playback, now| playback.ahead(now) >= ENOUGH);
    assert!(
        !run.playback()
            .fetches
            .iter()
            .any(|fetched| fetched.name == under_way),
        "{under_way} let go"
    );
    assert_eq!(
        served.asked()[before].1.as_deref(),
        Some("bytes=5000000-5399999")
    );

    // The last range is to its end.
    run.network(Speed::Unlimited, false);
    run.loader.seek(run.now, 97.0);
    run.until(|playback, _| playback.to_end);
    let last = served.asked().last().cloned().unwrap();
    assert_eq!(last.1.as_deref(), Some("bytes=9700000-9999999"));
}

/// With a decoder, what's loaded isn't played before the decoder gave
/// something of it, at its start and at a seek; where the decoder can give
/// nothing, it plays on.
#[test]
fn what_plays_waits_for_its_decoder() {
    let served = Served::start();
    let film = || Film::of(&[(100.0, 10_000_000)]);
    served.answer("film.mp4", Answer::media(10_000_000));
    let mut run = Run::told(
        &served,
        "film.mp4",
        Start::Seconds(0.0),
        1.0,
        Some(100.0),
        Speed::Unlimited,
    );
    let buffer = run.loader.buffer();
    buffer.set_decodes(true);
    let position = |run: &Run| run.playback().position(run.now);
    run.go(5.0);
    assert!(run.playback().playhead.waiting);
    assert_eq!(position(&run), 0.0, "nothing decoded");
    let mut decoder = Decoder::start(&buffer, film(), 0, 0.0);
    while !decoder.go_on(&buffer, 0.0) {
        run.go(0.0);
    }
    run.until(|playback, _| !playback.playhead.waiting);
    run.go(1.0);
    assert!((position(&run) - 1.0).abs() < 1e-6, "{}", position(&run));

    run.loader.seek(run.now, 50.0);
    run.go(5.0);
    assert_eq!(position(&run), 50.0, "nothing decoded from there");
    decoder.seek(1, 50.0);
    while !decoder.go_on(&buffer, 50.0) {
        run.go(0.0);
    }
    run.go(1.0);
    assert!((position(&run) - 51.0).abs() < 1e-6, "{}", position(&run));

    // From there it can give nothing.
    run.loader.seek(run.now, 2.0);
    run.go(5.0);
    assert_eq!(position(&run), 2.0);
    buffer.skip_seek_output(2);
    run.until(|playback, _| !playback.playhead.waiting);
    run.go(1.0);
    assert!((position(&run) - 3.0).abs() < 1e-6, "{}", position(&run));
}

/// Where a film takes more bytes a second at its end than at its start,
/// what its decoder is yet to read is kept, and fetched on from there.
#[test]
fn a_file_is_placed_by_where_its_decoder_reads() {
    let served = Served::start();
    // 100 s of 20 kB a second, then 100 s of 180 kB.
    let parts = [(100.0, 2_000_000), (100.0, 18_000_000)];
    served.answer("film.mkv", Answer::media(20_000_000));
    let mut run = Run::told(
        &served,
        "film.mkv",
        Start::Seconds(0.0),
        1.0,
        Some(200.0),
        Speed::Unlimited,
    );
    let buffer = run.loader.buffer();
    let mut decoder = Decoder::start(&buffer, Film::of(&parts), 0, 0.0);
    // As a whole it's 100 kB a second: by that, what plays 60 s before is
    // past where its decoder reads.
    while run.playback().position(run.now) < 95.0 {
        run.go(0.1);
        let position = run.playback().position(run.now);
        decoder.go_on(&buffer, position);
        assert_eq!(buffer.wanted(), None, "at {position} s");
    }
    let (runs, _) = buffer.runs();
    let [(from, to)] = runs[..] else {
        panic!("one run: {runs:?}");
    };
    assert!(from < 1_000_000, "a minute behind is kept, from {from}");
    assert!(to > decoder.at, "to {to}");
    let ahead = run.playback().ahead(run.now);
    assert!((AHEAD..AHEAD + 60.0).contains(&ahead), "{ahead} s ahead");
    let fetched: u64 = run.playback().fetches.iter().map(|it| it.bytes).sum();
    // The first tells what it is, and more of it may come than is kept.
    assert!((to..to + 64 * 1024).contains(&fetched), "{fetched} of {to}");
}

/// Before its decoder gave anything, a range under way that holds up what
/// its decoder waits for, as its index at its end, is let go of for that.
#[test]
fn a_range_that_holds_up_the_decoder_is_let_go_of() {
    let served = Served::start();
    served.answer("film.mp4", Answer::media(10_000_000));
    let mut run = Run::told(
        &served,
        "film.mp4",
        Start::Seconds(30.0),
        1.0,
        Some(100.0),
        mbit(1.0),
    );
    let buffer = run.loader.buffer();
    buffer.set_decodes(true);
    let mut piece = [0; 16];
    // Not its first, from its start.
    let under_way = |playback: &Playback| {
        (playback.fetching.as_ref())
            .is_some_and(|(name, bytes)| name.contains('–') && !name.contains(" 0–") && *bytes > 0)
    };
    // Its start, then its index, then from 30 s.
    assert_eq!(buffer.read(5_000_000, &mut piece), None);
    run.until(|playback, _| under_way(playback));
    let asked = |at: usize| served.asked()[at].1.clone().unwrap();
    assert_eq!(asked(1), "bytes=5000000-5399999");
    // What's coming in it is waited for.
    assert_eq!(buffer.read(5_300_000, &mut piece), None);
    run.go(0.1);
    assert_eq!(served.asked().len(), 2);
    assert_eq!(buffer.read(9_900_000, &mut piece), None);
    run.until(|_, _| served.asked().len() == 3);
    assert_eq!(asked(2), "bytes=9900000-9999999");

    // Once it gave something, what's ahead is let come.
    run.until(|_, _| buffer.wanted().is_none());
    assert_eq!(buffer.read(3_000_000, &mut piece), None);
    run.until(|_, _| buffer.wanted().is_none());
    assert_eq!(
        buffer.read(3_000_000, &mut piece),
        Some(buffer::Read::Bytes(16))
    );
    buffer.set_decoded_to(1, 30.0);
    let before = served.asked().len();
    run.until(|playback, _| under_way(playback) && served.asked().len() == before);
    assert_eq!(buffer.read(8_000_000, &mut piece), None);
    run.go(0.1);
    assert_eq!(served.asked().len(), before, "it goes on");
}

/// A stream of fewer bytes a second than guessed is placed by its decoder
/// too: what that's yet to read is kept.
#[test]
fn a_stream_is_placed_by_where_its_decoder_reads() {
    let served = Served::start();
    served.answer(
        "live.ts",
        Answer {
            ranged: false,
            kind: "video/mp2t",
            ..Answer::media(20_000_000)
        },
    );
    let mut run = Run::new(
        &served,
        "live.ts",
        Start::Seconds(0.0),
        1.0,
        Speed::Unlimited,
    );
    let buffer = run.loader.buffer();
    // 100 kB a second.
    let film = Film::of(&[(200.0, 20_000_000)]);
    let mut decoder = Decoder::start(&buffer, film, 0, 0.0);
    while run.playback().position(run.now) < 150.0 {
        run.go(0.1);
        let position = run.playback().position(run.now);
        decoder.go_on(&buffer, position);
        let (runs, _) = buffer.runs();
        let held = runs
            .iter()
            .any(|&(from, to)| (from..=to).contains(&decoder.at));
        assert!(held, "at {position} s: {} of {runs:?}", decoder.at);
    }
    assert!(buffer.runs().0[0].0 > 5_000_000, "far behind is let go of");
}

/// A stream, which says no length, is read as it comes, in one fetch.
#[test]
fn a_stream_is_read_as_it_comes() {
    let served = Served::start();
    served.answer(
        "live.ts",
        Answer {
            ranged: false,
            kind: "video/mp2t",
            ..Answer::media(50_000_000)
        },
    );
    let mut run = Run::new(
        &served,
        "live.ts",
        Start::Seconds(0.0),
        1.0,
        Speed::Unlimited,
    );
    // Of a stream, how many bytes a second is guessed.
    run.until(|playback, now| playback.ahead(now) >= AHEAD);
    run.go(5.0);
    let playback = run.playback();
    let ahead = playback.ahead(run.now);
    assert!(ahead < AHEAD + 1.0, "read as it plays: {ahead} s ahead");
    assert!(!playback.to_end);
    run.until(|playback, _| playback.to_end);
    assert_eq!(served.asked(), [("/live.ts".to_owned(), None)]);
    let playback = run.playback();
    assert_eq!(playback.failed, None);
    assert_eq!(playback.fetches[0].bytes, 50_000_000);
}

/// A segment that's not there fails it for good at once; one the server
/// can't give now is tried again, and fails it once it's tried as often
/// as it's tried.
#[test]
fn a_segment_that_answers_404_fails_it() {
    let served = stream();
    served.answer("2/3.m4s", Answer::status(404));
    let mut run = Run::new(&served, "master.m3u8", Start::Seconds(0.0), 1.0, mbit(1.2));
    run.until(|playback, _| playback.failed.is_some());
    let failed = run.playback().failed.unwrap();
    assert_eq!(failed.to_string(), "3.m4s: HTTP 404");
    let tries = served
        .asked()
        .iter()
        .filter(|(path, _)| path == "/2/3.m4s")
        .count();
    assert_eq!(tries, 1);

    let served = stream();
    served.answer("2/3.m4s", Answer::status(503));
    let mut run = Run::new(&served, "master.m3u8", Start::Seconds(0.0), 1.0, mbit(1.2));
    run.until(|playback, _| playback.failed.is_some());
    let tries: Vec<_> = run
        .playback()
        .fetches
        .iter()
        .filter(|fetched| fetched.name == "3.m4s")
        .map(|fetched| fetched.started)
        .collect();
    assert_eq!(tries.len(), TRIES as usize);
    assert!(tries.windows(2).all(|tries| tries[0] - tries[1] == RETRY));
    assert_eq!(
        run.playback().failed.unwrap().to_string(),
        "3.m4s: HTTP 503"
    );
}

/// Fetches that fail and then come are each tried again as many times:
/// the tries start again with each that comes.
#[test]
fn failures_apart_are_each_tried_again() {
    let served = stream();
    let asked = |served: &Served, path: &str| {
        served
            .asked()
            .iter()
            .filter(|(asked, _)| asked == path)
            .count()
    };
    let mut run = Run::new(&served, "master.m3u8", Start::Seconds(0.0), 1.0, mbit(1.2));
    for segment in ["2/3.m4s", "2/5.m4s", "2/7.m4s"] {
        let size = (VERSIONS[2].0 as f64 * SEGMENT / 8.0) as usize;
        served.answer(segment, Answer::status(503));
        let path = format!("/{segment}");
        run.until(|_, _| asked(&served, &path) == TRIES as usize - 1);
        served.answer(segment, Answer::media(size));
        run.until(|_, _| asked(&served, &path) == TRIES as usize);
    }
    run.until(|playback, _| playback.loaded.end_from(0.0) >= 16.0);
    assert_eq!(run.playback().failed, None);
}

/// A playlist that doesn't parse fails it for good.
#[test]
fn a_playlist_that_does_not_parse_fails_it() {
    let served = stream();
    served.answer(
        "2/video.m3u8",
        Answer::playlist("#EXTM3U\n#EXTINF:two,\n0.m4s\n"),
    );
    let mut run = Run::new(
        &served,
        "master.m3u8",
        Start::Seconds(0.0),
        1.0,
        Speed::Unlimited,
    );
    run.until(|playback, _| playback.failed.is_some());
    assert_eq!(
        run.playback().failed.unwrap().to_string(),
        "video.m3u8: a segment that is not one: #EXTINF:two,"
    );

    let served = Served::start();
    served.answer("master.m3u8", Answer::playlist("<html>Not here</html>"));
    let mut run = Run::new(
        &served,
        "master.m3u8",
        Start::Seconds(0.0),
        1.0,
        Speed::Unlimited,
    );
    run.until(|playback, _| playback.failed.is_some());
    assert_eq!(
        run.playback().failed.unwrap().to_string(),
        "master.m3u8: not an HLS playlist"
    );
}

/// `bytes` of media, each byte told by where it is.
fn counted(bytes: usize) -> Answer {
    Answer {
        body: Arc::new((0..bytes).map(|at| (at % 251) as u8).collect()),
        ..Answer::media(0)
    }
}

/// All the buffer holds of a file from its start, as far as it goes on.
fn held_from_start(buffer: &Buffer) -> Vec<u8> {
    let mut held = Vec::new();
    let mut piece = vec![0; 100_000];
    while let Some(buffer::Read::Bytes(read)) = buffer.read(held.len() as u64, &mut piece) {
        held.extend_from_slice(&piece[..read]);
    }
    held
}

/// What's fetched of a file is in the buffer for the decoder as it was
/// served, from its first fetch to its end.
#[test]
fn a_files_bytes_go_to_the_buffer() {
    let served = Served::start();
    let film = counted(1_000_000);
    served.answer("film.mp4", film.clone());
    let mut run = Run::told(
        &served,
        "film.mp4",
        Start::Seconds(0.0),
        1.0,
        Some(10.0),
        Speed::Unlimited,
    );
    let buffer = run.loader.buffer();
    run.until(|playback, _| playback.to_end);
    assert_eq!(
        buffer.wait_kind(),
        Some(buffer::Kind::File(buffer::File {
            whole: Some(1_000_000),
            ranged: true,
        }))
    );
    assert_eq!(held_from_start(&buffer), *film.body);
    let mut piece = [0; 4];
    assert_eq!(buffer.read(1_000_000, &mut piece), Some(buffer::Read::End));
}

/// Bytes the decoder waits for are fetched first, though they're far
/// ahead of what it keeps; past the end, none are.
#[test]
fn bytes_the_decoder_wants_are_fetched_first() {
    let served = Served::start();
    // 100 s of 100 kB a second: ranges of 4 s, 400 kB.
    let film = counted(10_000_000);
    served.answer("film.mp4", film.clone());
    let mut run = Run::told(
        &served,
        "film.mp4",
        Start::Seconds(0.0),
        1.0,
        Some(100.0),
        Speed::Unlimited,
    );
    let buffer = run.loader.buffer();
    run.until(|playback, now| playback.ahead(now) >= AHEAD);
    let before = served.asked().len();
    let mut piece = [0; 8];
    assert_eq!(buffer.read(8_100_000, &mut piece), None);
    assert_eq!(buffer.wanted(), Some(8_100_000));
    run.until(|_, _| buffer.wanted().is_none());
    assert_eq!(
        served.asked()[before].1.as_deref(),
        Some("bytes=8100000-8499999")
    );
    assert_eq!(
        buffer.read(8_100_000, &mut piece),
        Some(buffer::Read::Bytes(8))
    );
    assert_eq!(piece, film.body[8_100_000..8_100_008]);
    // It keeps what's ahead as before.
    let asked = served.asked().len();
    run.go(1.0);
    assert_eq!(served.asked().len(), asked);

    // Past the end, there's nothing to fetch: it goes on from 32 s.
    assert_eq!(buffer.read(20_000_000, &mut piece), Some(buffer::Read::End));
    assert_eq!(buffer.wanted(), None);
    run.go(2.0);
    let ranges: Vec<_> = served.asked()[asked..]
        .iter()
        .map(|(_, range)| range.clone().unwrap())
        .collect();
    assert_eq!(ranges, ["bytes=3200000-3599999"]);
}

/// Segments go to the buffer with their version's init segment, placed
/// where they play, and the subtitles' cues with them.
#[test]
fn segments_go_to_the_buffer() {
    let served = stream();
    let mut run = Run::new(
        &served,
        "master.m3u8",
        Start::Seconds(0.0),
        1.0,
        Speed::Unlimited,
    );
    let buffer = run.loader.buffer();
    run.until(|playback, now| playback.ahead(now) >= AHEAD);
    assert_eq!(buffer.wait_kind(), Some(buffer::Kind::Segments));
    let first = buffer.segment_from(0.0).unwrap();
    assert_eq!(
        (first.name.as_str(), first.start, first.duration),
        ("0.m4s", 0.0, 2.0)
    );
    assert_eq!(first.init.as_ref().map(|init| init.len()), Some(1_000));
    // Of the lightest version, which it starts with.
    let lightest = VERSIONS
        .iter()
        .map(|&(bandwidth, _)| bandwidth)
        .min()
        .unwrap();
    assert_eq!(
        first.bytes.len(),
        (lightest as f64 * SEGMENT / 8.0) as usize
    );
    assert_eq!(first.whole().len(), first.bytes.len() + 1_000);
    let later = buffer.segment_from(9.0).unwrap();
    assert_eq!((later.name.as_str(), later.start), ("4.m4s", 8.0));
    assert!(!buffer.cues().is_empty());
    assert!(buffer.cues().iter().all(|cue| &**cue == "WEBVTT\n"));
}

/// What's played more than a minute ago is let go of: segments, and a
/// file's bytes.
#[test]
fn what_is_far_behind_is_let_go() {
    let served = stream();
    let mut run = Run::new(
        &served,
        "master.m3u8",
        Start::Seconds(0.0),
        1.0,
        Speed::Unlimited,
    );
    let buffer = run.loader.buffer();
    run.go(100.0);
    let position = run.playback().position(run.now);
    assert!(position > BEHIND + 30.0, "{position}");
    let kept = buffer.segment_from(0.0).unwrap();
    assert!(
        kept.end() > position - BEHIND,
        "{} at {position}",
        kept.start
    );
    assert!(
        kept.start <= position - BEHIND,
        "{} at {position}",
        kept.start
    );

    let served = Served::start();
    served.answer("film.mp4", counted(10_000_000));
    let mut run = Run::told(
        &served,
        "film.mp4",
        Start::Seconds(0.0),
        1.0,
        Some(100.0),
        Speed::Unlimited,
    );
    let buffer = run.loader.buffer();
    run.go(80.0);
    // All of it came: a turn at 80 s, which lets go of what's before
    // 20 s, at 100 kB a second the first 2 MB.
    run.go(0.0);
    let mut piece = [0; 8];
    assert_eq!(buffer.read(0, &mut piece), None);
    assert_eq!(buffer.read(1_000_000, &mut piece), None);
    assert_eq!(
        buffer.read(2_100_000, &mut piece),
        Some(buffer::Read::Bytes(8))
    );
    assert_eq!(
        buffer.read(7_000_000, &mut piece),
        Some(buffer::Read::Bytes(8))
    );
}

/// The length of a file that its decoder finds takes the place of the
/// guess it's fetched by, and places where a share starts; a length that
/// was told stays, and none is no length.
#[test]
fn a_files_length_comes_from_its_decoder() {
    let served = Served::start();
    served.answer("film.mp4", Answer::media(10_000_000));
    let mut run = Run::new(
        &served,
        "film.mp4",
        Start::Share(0.5),
        1.0,
        Speed::Unlimited,
    );
    let buffer = run.loader.buffer();
    // By the rate guessed, it's all fetched.
    run.go(1.0);
    assert_eq!(run.playback().duration, None);
    assert_eq!(buffer.sought(), None, "no start till its length is known");
    buffer.found_duration(0.0);
    run.go(1.0);
    assert_eq!(run.playback().duration, None);

    buffer.found_duration(100.0);
    run.go(1.0);
    let playback = run.playback();
    assert_eq!(playback.duration, Some(100.0));
    assert_eq!(buffer.sought().map(|sought| sought.to), Some(50.0));
    let position = playback.position(run.now);
    assert!(position >= 50.0, "{position}");
    let ahead = playback.ahead(run.now);
    assert!(
        (position + ahead - 100.0).abs() < 1e-6,
        "all of it: {ahead} s ahead"
    );
    // Played on past 80 s, what's 60 s behind goes by the rate its length
    // gives, 100 kB a second: about 2 MB.
    run.go(30.0);
    run.go(0.0);
    let mut piece = [0; 8];
    assert_eq!(buffer.read(1_000_000, &mut piece), None);
    assert_eq!(
        buffer.read(5_000_000, &mut piece),
        Some(buffer::Read::Bytes(8))
    );

    // Found before the file is, it's fetched by it from the first: 100
    // kB a second, in ranges of 4 s.
    let served = Served::start();
    served.answer("film.mp4", Answer::media(10_000_000));
    let mut run = Run::new(
        &served,
        "film.mp4",
        Start::Seconds(0.0),
        1.0,
        Speed::Unlimited,
    );
    run.loader.buffer().found_duration(100.0);
    run.until(|playback, now| playback.ahead(now) >= AHEAD);
    assert_eq!(run.playback().duration, Some(100.0));
    assert_eq!(served.asked()[1].1.as_deref(), Some("bytes=400000-799999"));

    let mut run = Run::told(
        &served,
        "film.mp4",
        Start::Seconds(0.0),
        1.0,
        Some(100.0),
        Speed::Unlimited,
    );
    run.loader.buffer().found_duration(50.0);
    run.go(1.0);
    assert_eq!(run.playback().duration, Some(100.0));
}

/// Played on, it's where it ends from when it gets there, as the time it
/// gets there was worked out, however that was rounded.
#[test]
fn played_on_it_is_at_its_end_from_when_it_gets_there() {
    let since = Instant::now();
    for step in 1..=1_000 {
        let position = f64::from(step) * 0.0137;
        let end = position + f64::from(step) * 0.0031;
        let rate = [1.0, 0.5, 2.0, 1.25, 3.0][step as usize % 5];
        let playhead = Playhead {
            position,
            since,
            rate,
            waiting: false,
        };
        let reached = playhead.reaches(end).expect("it gets there");
        assert_eq!(
            playhead.at(reached, end),
            end,
            "{position} to {end} at {rate}"
        );
        let before = reached - Duration::from_nanos(1);
        assert!(
            playhead.at(before, end) < end,
            "{position} to {end} at {rate}"
        );
    }
}

/// All of it loaded and playing, it waits only till it gets to its end,
/// where it ended; then it waits to be told.
#[test]
fn all_of_it_loaded_it_waits_till_it_gets_to_its_end() {
    let served = Served::start();
    let playlist = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-PLAYLIST-TYPE:VOD\n\
                    #EXTINF:2.000,\n0.ts\n#EXTINF:1.700,\n1.ts\n#EXT-X-ENDLIST\n";
    served.answer("video.m3u8", Answer::playlist(playlist));
    served.answer("0.ts", Answer::media(1_000));
    served.answer("1.ts", Answer::media(1_000));
    let mut run = Run::new(
        &served,
        "video.m3u8",
        Start::Seconds(0.0),
        1.0,
        Speed::Unlimited,
    );
    run.until(|playback, _| playback.to_end && !playback.playhead.waiting);
    let playback = run.playback();
    let end = playback.playhead.reaches(3.7).expect("it gets there");
    assert!(end > run.now);
    assert_eq!(run.loader.turn(run.now), Next::At(end));
    assert!(!playback.ended(end - Duration::from_nanos(1)));
    assert!(playback.ended(end));
    assert_eq!(playback.position(end), 3.7);
    assert_eq!(run.loader.turn(end), Next::Told);
}

/// Not all of it loaded, or how long it lasts not known, it hasn't ended,
/// wherever it is.
#[test]
fn what_is_not_all_loaded_has_not_ended() {
    let served = Served::start();
    let now = Instant::now();
    let set = Set {
        speed: Speed::Unlimited,
        cut: false,
    };
    let start = Start::Seconds(4.0);
    let url = served.url("video.m3u8");
    let mut playback = Loader::new(Client::default(), url, start, 0.0, None, set, now).playback();
    playback.to_end = true;
    assert!(!playback.ended(now), "no duration");
    playback.duration = Some(4.0);
    assert!(playback.ended(now));
    playback.to_end = false;
    assert!(!playback.ended(now), "not all loaded");
}
