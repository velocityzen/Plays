use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::FutureExt;
use subtitles::webvtt::Line;
use subtitles::{Placement, Text};

use super::*;
use crate::added::{Added, AddedKind};
use crate::audio::Mixer;
use crate::decoder::{MediaInfo, Prefetch, Previewed, Shared};
use crate::frame_cache;
use crate::still::{self, Still};
use crate::testing::http::Unsized;
use crate::testing::test_folder;
use crate::testing::{Gate, changes, until, wait_for_change};
use crate::testing::{fixture, forced_media, http, made, stream_media};
use crate::tests::{
    caught_up, idle, looked_again, play_until, settled, step, step_heard, stepped_options,
    subtitle_text, tracks_media,
};
use crate::tracks::TrackKind;

/// A step of a player's time as a test plays it on: 10 ms, as long as an
/// output's buffer.
const STEP: Duration = Duration::from_millis(10);

/// A frame's time, at 25 frames a second.
const FRAME: Duration = Duration::from_millis(40);

/// How far a player's time steps at a time while a thread a test slowed
/// waits for it: a millisecond, as each slowing is a whole number of them.
const TAKING_STEP: Duration = Duration::from_millis(1);

/// Options for a player on a time of its own, which stands still till the
/// test steps it.
fn stepped(autoplay: bool, looping: bool) -> PlayerOptions {
    stepped_options(autoplay, looping).0
}

/// The time `player` plays by, which the test steps.
fn time_of(player: &Player) -> Time {
    player.shared.time().clone()
}

/// Tick `player` till `done`, looked at after each tick: however long its
/// threads take, with no deadline. Its time steps on, a millisecond at a
/// time, only while each thread a test slowed waits for it
/// (`Shared::taking`).
pub(super) fn ticked_till(player: &mut Player, mut done: impl FnMut(&mut Player) -> bool) {
    loop {
        let seen = changes();
        player.tick();
        if done(player) {
            return;
        }
        if player.shared.taking() {
            player.shared.time().step(TAKING_STEP);
        } else {
            wait_for_change(seen);
        }
    }
}

/// As `ticked_till`, not ticking `player`.
fn waited_till(player: &Player, mut done: impl FnMut(&Player) -> bool) {
    loop {
        let seen = changes();
        if done(player) {
            return;
        }
        if player.shared.taking() {
            player.shared.time().step(TAKING_STEP);
        } else {
            wait_for_change(seen);
        }
    }
}

/// Play `player` on, its time a step of `by` on at a time once it has
/// what's due in it (`caught_up`) and its decoder has looked again at all
/// it has to do (`looked_again`), till `done`, or for 10 seconds of its
/// time at most: whether it was done. `done` looks at it before each
/// step, with the sound heard in the step before, a frame at a time, as
/// `mixer` mixed it as it was heard, if it plays to one. Stepped on in
/// the middle of a packet, past its slowing, the decoder would take the
/// step as what decoding the packet took (`rests_after`).
fn play_on(
    player: &mut Player,
    mixer: Option<&Mixer>,
    by: Duration,
    mut done: impl FnMut(&mut Player, &[[f32; 2]]) -> bool,
) -> bool {
    let time = time_of(player);
    let frames = mixer.map_or(0, |mixer| {
        (by.as_secs_f64() * f64::from(mixer.sample_rate())).round() as usize
    });
    let mut buffer = vec![0.0f32; frames * 2];
    let mut heard = 0;
    let steps = Duration::from_secs(10).div_duration_f64(by).ceil() as usize;
    for _ in 0..steps {
        caught_up(player, by);
        if done(player, &buffer.as_chunks::<2>().0[..heard]) {
            return true;
        }
        if let Some(mixer) = mixer {
            mixer.mix(&mut buffer, 0.0, time.now());
            heard = frames;
        }
        looked_again(player);
        time.step(by);
    }
    false
}

/// Play `player` on for `steps` steps of `by`, as `play_on` does: the
/// sound heard, a frame at a time.
fn played_steps(
    player: &mut Player,
    mixer: Option<&Mixer>,
    by: Duration,
    steps: usize,
) -> Vec<[f32; 2]> {
    let (mut heard, mut taken) = (Vec::new(), 0);
    play_on(player, mixer, by, |_, sound| {
        heard.extend_from_slice(sound);
        taken += 1;
        taken > steps
    });
    heard
}

/// How many frames of `sound` are heard on the left.
fn heard_in(sound: &[[f32; 2]]) -> usize {
    sound.iter().filter(|frame| frame[0].abs() > 1e-6).count()
}

/// A live HLS playlist of the stream's second-long segments `first` to
/// `last`, as a server has it at some moment.
fn live(folder: &Path, first: usize, last: usize) {
    live_saying(folder, first, last, "");
}

/// As `live`, its playlist also saying `tags`, a line each.
fn live_saying(folder: &Path, first: usize, last: usize, tags: &str) {
    let mut text = format!(
        "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:{first}\n{tags}"
    );
    for n in first..=last {
        text.push_str(&format!("#EXTINF:1.0,\nsegment{n}.ts\n"));
    }
    fs::write(folder.join("live.m3u8"), text).unwrap();
}

/// A folder of the stream's segments, served, its live playlist listing
/// `first` to `last`; and a player playing it, once it has started.
fn playing_live(test: &str, first: usize, last: usize) -> (PathBuf, Player) {
    playing_live_saying(test, first, last, "")
}

/// A folder of the stream's segments.
fn segments(test: &str) -> PathBuf {
    let made = stream_media().join("hls");
    let folder = test_folder(test);
    fs::create_dir_all(&folder).unwrap();
    for n in 0..4 {
        let segment = format!("segment{n}.ts");
        fs::copy(made.join(&segment), folder.join(&segment)).unwrap();
    }
    folder
}

/// As `playing_live`, its playlist also saying `tags`, a line each.
fn playing_live_saying(test: &str, first: usize, last: usize, tags: &str) -> (PathBuf, Player) {
    let folder = segments(test);
    live_saying(&folder, first, last, tags);
    let addr = http::serve(folder.clone(), None);
    let source = Source::parse_url(&format!("http://{addr}/live.m3u8")).unwrap();
    let mut player = Player::open(source, None, stepped(true, false));
    started(&mut player);
    (folder, player)
}

/// Tick `player`, a live stream, till it has started, showing a frame.
#[track_caller]
fn started(player: &mut Player) {
    ticked_till(player, |player| {
        (player.has_started() && player.frame_pts().is_some()) || player.error().is_some()
    });
    assert_eq!(player.error(), None);
    assert!(player.is_live());
}

/// Tick `player` until it has what it waits for; where it shows.
#[track_caller]
fn landed(player: &mut Player) -> f64 {
    ticked_till(player, |player| {
        (!player.is_buffering() && player.frame_pts().is_some()) || player.error().is_some()
    });
    assert_eq!(player.error(), None, "at {:?}", player.frame_pts());
    player.frame_pts().unwrap()
}

/// As `landed`, for a live stream whose server sends no more once it has
/// sent all it has: its time moves on as it waits, a `FRAME` at a time
/// once it has what's due, as the app's does. Landed less than a second
/// before where its server stops, it can't read a second ahead
/// (`STREAM_START_SECONDS`), and plays once it has waited
/// `STREAM_MAX_WAIT`.
#[track_caller]
fn landed_live(player: &mut Player) -> f64 {
    let landed = play_on(player, None, FRAME, |player, _| {
        (!player.is_buffering() && player.frame_pts().is_some()) || player.error().is_some()
    });
    assert!(landed, "it waits on, at {:?}", player.frame_pts());
    assert_eq!(player.error(), None, "at {:?}", player.frame_pts());
    player.frame_pts().unwrap()
}

#[test]
fn a_live_stream_paused_plays_on_from_where_it_is_now() {
    let (folder, mut player) = playing_live("live-edge", 0, 1);
    player.pause();
    let paused = player.frame_pts().unwrap();
    assert!(paused < 1.0, "paused in the first segment, at {paused}");

    // While it's paused, the stream goes on.
    live(&folder, 2, 3);
    player.play();
    assert!(
        player.is_buffering(),
        "it waits for where the stream is now"
    );
    let now = landed(&mut player);
    assert!(now > 1.9, "from the third segment, not {now}");
    assert!(player.position() > 1.9, "at {}", player.position());
}

#[test]
fn a_live_stream_seeks_back_within_what_its_server_keeps_and_on_to_live() {
    // Opened three segments from the live edge: the first is before it.
    let (_folder, mut player) = playing_live("live-seeks", 0, 3);
    let opened = player.frame_pts().unwrap();
    assert!(
        opened.abs() < 0.1,
        "its time starts where it opened, not {opened}"
    );
    assert!(player.seeks_back());
    assert!(player.behind_live().unwrap() < LIVE_NEAR, "it plays live");

    player.seek(Seconds(-0.5));
    let back = landed(&mut player);
    assert!(
        (back + 0.5).abs() < 0.1,
        "half a second before it opened, not {back}"
    );
    assert!(player.behind_live().unwrap() > 0.4);

    // No further back than the server keeps: where it lands, it says.
    player.seek(Seconds(-100.0));
    let first = landed(&mut player);
    assert!(
        (first + 1.0).abs() < 0.1,
        "the first segment's start, not {first}"
    );
    assert!(
        (player.position() - first).abs() < 0.3,
        "at {}",
        player.position()
    );

    // Past the live edge, it's live again.
    player.seek(Seconds(100.0));
    assert!(player.is_buffering(), "it opens the stream again");
    let live = landed(&mut player);
    assert!((live - opened).abs() < 0.1, "where it opened, not {live}");
    assert!(player.behind_live().unwrap() < LIVE_NEAR);
}

#[test]
fn a_live_stream_paused_behind_live_plays_on_from_where_it_paused() {
    let (_folder, mut player) = playing_live("live-behind", 0, 3);
    let opened = player.frame_pts().unwrap();
    player.seek(Seconds(-0.5));
    let back = landed(&mut player);
    player.pause();
    player.play();
    assert!(!player.is_buffering(), "it plays on as it was");
    let on = landed(&mut player);
    assert!(on - back < 0.2, "from {back}, not {on}");
    assert!(player.behind_live().unwrap() > 0.4);

    player.go_live();
    assert!(player.is_buffering(), "and goes live when asked");
    let live = landed(&mut player);
    assert!((live - opened).abs() < 0.1, "where it opened, not {live}");
}

#[test]
fn a_live_stream_sent_live_from_behind_is_at_its_edge_again() {
    let (_folder, mut player) = playing_live("live-behind-and-back", 0, 3);
    player.seek(Seconds(-0.5));
    landed(&mut player);
    player.go_live();
    landed(&mut player);
    player.go_live();
    assert!(!player.is_buffering(), "it's live already");
}

#[test]
fn a_live_stream_that_asks_to_start_back_from_its_edge_opens_there_and_goes_on_to_live() {
    let start = "#EXT-X-START:TIME-OFFSET=0\n";
    let (_folder, mut player) = playing_live_saying("live-start", 0, 3, start);
    let opened = player.frame_pts().unwrap();
    assert!(opened.abs() < 0.1, "its time starts there, not {opened}");
    let behind = player.behind_live().unwrap();
    assert!(
        (behind - 1.0).abs() < 0.1,
        "in the first of four segments, {behind} behind"
    );

    player.go_live();
    assert!(player.is_buffering(), "it opens the stream again");
    let live = landed(&mut player);
    assert!(
        (live - 1.0).abs() < 0.1,
        "three segments from the end, not {live}"
    );
    assert!(player.behind_live().unwrap() < 0.1, "live");
}

#[test]
fn a_live_stream_that_asks_to_start_too_near_its_edge_opens_at_it() {
    for offset in ["-0.5", "3.9", "1000", "soon"] {
        let start = format!("#EXT-X-START:TIME-OFFSET={offset},PRECISE=YES\n");
        let test = format!("live-start-near{offset}");
        let (_folder, mut player) = playing_live_saying(&test, 0, 3, &start);
        assert!(player.behind_live().unwrap() < 0.1, "{offset}: live");
        player.go_live();
        assert!(!player.is_buffering(), "{offset}: it's live already");
        // The first segment is before where it opened.
        player.seek(Seconds(-100.0));
        let first = landed(&mut player);
        assert!((first + 1.0).abs() < 0.1, "{offset}: at {first}");
    }
}

/// A stream of the stream's four second-long segments, that ends, on disk,
/// asking to start as `start` says; and a player opening it.
fn opening_asking(test: &str, start: &str) -> Player {
    let folder = segments(test);
    live_saying(&folder, 0, 3, &format!("#EXT-X-START:{start}\n"));
    let list = folder.join("live.m3u8");
    let text = fs::read_to_string(&list).unwrap() + "#EXT-X-ENDLIST\n";
    fs::write(&list, text).unwrap();
    Player::open(Source::File(list), None, stepped(false, false))
}

#[test]
fn a_stream_that_ends_starts_where_it_asks_to() {
    for (name, start, at) in [
        ("segment", "TIME-OFFSET=2.5", 2.0),
        ("exact", "TIME-OFFSET=2.5,PRECISE=YES", 2.5),
        ("from-end", "TIME-OFFSET=-1.5,PRECISE=YES", 2.5),
        ("past-end", "TIME-OFFSET=1000,PRECISE=YES", 3.0),
        ("before-start", "TIME-OFFSET=-1000", 0.0),
        ("unread", "TIME-OFFSET=soon", 0.0),
    ] {
        let mut player = opening_asking(&format!("start-{name}"), start);
        let shown = landed(&mut player);
        assert!((shown - at).abs() < 0.045, "{start}: at {shown}");
        assert!((player.position() - at).abs() < 0.045, "{start}");
        let duration = player.duration().unwrap();
        assert!((duration - 4.0).abs() < 0.2, "{start}: all of it");

        player.seek(Seconds(0.0));
        let first = landed(&mut player);
        assert!(first.abs() < 0.045, "{start}: its start at {first}");
    }
}

#[test]
fn a_stream_starts_where_its_master_playlist_asks_over_its_own() {
    let folder = segments("start-master");
    live_saying(&folder, 0, 3, "#EXT-X-START:TIME-OFFSET=3\n");
    let own = fs::read_to_string(folder.join("live.m3u8")).unwrap();
    fs::write(folder.join("own.m3u8"), own + "#EXT-X-ENDLIST\n").unwrap();
    for (start, at) in [("#EXT-X-START:TIME-OFFSET=1.2\n", 1.0), ("", 3.0)] {
        let master = folder.join("master.m3u8");
        let variant = "#EXT-X-STREAM-INF:BANDWIDTH=1000000\nown.m3u8\n";
        fs::write(&master, format!("#EXTM3U\n{start}{variant}")).unwrap();
        let mut player = Player::open(Source::File(master), None, stepped(false, false));
        let shown = landed(&mut player);
        assert!((shown - at).abs() < 0.045, "{start:?}: at {shown}");
    }
}

#[test]
fn a_stream_isnt_known_till_its_where_it_asks_to_start() {
    let mut player = opening_asking("start-known", "TIME-OFFSET=2.5,PRECISE=YES");
    crate::testing::until(|| {
        player.hear();
        player.info().is_some()
    });
    assert!(!player.is_known(), "at {}", player.position());
    player.tick();
    assert!(player.is_known());
    assert!(
        (player.position() - 2.5).abs() < 1e-9,
        "where it's to start"
    );
}

#[test]
fn a_stream_sought_as_it_opens_starts_there_not_where_it_asks_to() {
    let mut player = opening_asking("start-sought", "TIME-OFFSET=2.5");
    player.seek(Seconds(1.0));
    let shown = landed(&mut player);
    assert!((shown - 1.0).abs() < 0.045, "at {shown}");
}

/// Past `LIVE_NEAR`, as far as a player falls behind live in it.
fn past_live_near() -> Duration {
    Duration::from_secs_f64(LIVE_NEAR) + FRAME
}

#[test]
fn a_live_stream_paused_at_its_edge_falls_behind_it() {
    let (_folder, mut player) = playing_live("live-paused-behind", 0, 3);
    let opened = player.frame_pts().unwrap();
    played_to(&mut player, opened + 0.2);
    player.pause();
    assert!(player.behind_live().unwrap() < 1e-9, "at its edge");
    // As long as it's paused, the stream goes on.
    time_of(&player).step(past_live_near());
    let behind = player.behind_live().unwrap();
    assert!(
        (behind - past_live_near().as_secs_f64()).abs() < 1e-6,
        "{behind} behind"
    );
    assert!(behind > LIVE_NEAR);
}

#[test]
fn a_live_stream_played_out_and_sent_live_is_played_out_still_once_there() {
    let (folder, mut player) = playing_live("live-played-out", 0, 1);
    let playlist = folder.join("live.m3u8");
    let mut listed = fs::read_to_string(&playlist).unwrap();
    listed.push_str("#EXT-X-ENDLIST\n");
    fs::write(&playlist, listed).unwrap();
    let played_out = play_on(&mut player, None, FRAME, |player, _| {
        player.has_played_out()
    });
    assert!(played_out, "{:?}", player.error());
    time_of(&player).step(past_live_near());
    let behind = player.behind_live().unwrap();
    assert!(behind > LIVE_NEAR, "{behind} behind");

    player.go_live();
    assert!(
        player.is_buffering() && player.has_played_out(),
        "it waits for where the stream is now, played out still"
    );
    landed(&mut player);
    assert_eq!(player.error(), None);
    assert!(player.has_played_out() && !player.is_playing());
}

/// The stream served live as MPEG-TS over HTTP, whose server keeps none
/// of it, as fast as it plays; and a player playing it, once it has
/// started.
fn playing_live_ts() -> Player {
    let player = playing_live_ts_recording(stepped(true, false).live_recording);
    assert!(player.seeks_back());
    player
}

/// A live MPEG-TS stream playing, of whose `live_recording` bytes are
/// recorded.
fn playing_live_ts_recording(live_recording: u64) -> Player {
    let addr = http::serve_live(stream_media().join("stream.ts"), 4.0);
    let source = Source::parse_url(&format!("http://{addr}/live.ts")).unwrap();
    let options = PlayerOptions {
        live_recording,
        ..stepped(true, false)
    };
    let mut player = Player::open(source, None, options);
    started(&mut player);
    player
}

/// The seconds from the first picture to the last that `player` has of the
/// `part` of its stream, by its own positions, read again.
fn read_again(player: &Player, part: (f64, f64)) -> Result<(f64, f64), String> {
    let source = player.part_source().expect("a part to read again");
    let text = |err: anyhow::Error| format!("{err:#}");
    let mut again = source.open(|| false).map_err(text)?;
    let from = source.start() + part.0;
    again.seek(from, from).map_err(text)?;
    let video = again.video().unwrap();
    let time_base = f64::from(again.streams()[video].time_base);
    let (mut first, mut last) = (f64::INFINITY, f64::NEG_INFINITY);
    while let Some(packet) = again.read().map_err(text)? {
        if packet.stream() != video {
            continue;
        }
        let shows = packet.pts().unwrap() as f64 * time_base - source.start();
        first = first.min(shows);
        last = last.max(shows);
        if shows >= part.1 {
            break;
        }
    }
    Ok((first, last))
}

#[test]
fn what_was_recorded_of_a_live_stream_is_read_again() {
    let mut player = playing_live_ts();
    played_to(&mut player, 2.5);
    let (first, last) = read_again(&player, (1.0, 2.0)).unwrap();
    assert!(
        (0.0..=1.0).contains(&first),
        "a keyframe before it: {first}"
    );
    assert!(last >= 2.0, "{last}");
}

#[test]
fn what_a_server_keeps_of_a_live_stream_is_read_again() {
    let (folder, mut player) = playing_live("player-part", 0, 3);
    played_to(&mut player, 0.2);
    // It plays from the third segment from the end, and one is before that.
    let (first, last) = read_again(&player, (-0.8, 0.5)).unwrap();
    assert!((-1.1..=-0.8).contains(&first), "{first}");
    assert!(last >= 0.5, "{last}");
    let why = read_again(&player, (-1.6, 0.5)).unwrap_err();
    assert_eq!(why, "the server no longer has the start of this part");
    fs::remove_file(folder.join("segment1.ts")).unwrap();
    let why = read_again(&player, (-0.8, 0.5)).unwrap_err();
    assert!(
        why.starts_with("a piece of the stream didn't come"),
        "{why}"
    );
}

#[test]
fn a_part_is_read_again_only_of_a_stream_that_someone_keeps() {
    let unrecorded = playing_live_ts_recording(0);
    assert!(!unrecorded.seeks_back());
    assert!(unrecorded.part_source().is_none(), "nobody keeps it");
    let file = Source::File(fixture("clip.mp4"));
    let mut player = Player::open(file, None, stepped(true, false));
    ticked_till(&mut player, |player| player.is_known());
    assert!(player.part_source().is_none(), "a file is read as itself");

    let addr = http::serve(stream_media(), None);
    let source = Source::parse_url(&format!("http://{addr}/hls/vod.m3u8")).unwrap();
    let mut player = Player::open(source, None, stepped(true, false));
    assert!(player.part_source().is_none(), "not known yet");
    ticked_till(&mut player, |player| player.is_known());
    let (first, last) = read_again(&player, (1.5, 2.5)).unwrap();
    assert!(first <= 1.5 && last >= 2.5, "{first} to {last}");
}

/// A film of 4 seconds, whose file says how long it is, and is longer than
/// what FFmpeg keeps of what it read.
fn film() -> PathBuf {
    let stream = stream_media().join("stream.ts");
    let args = ["-i", stream.to_str().unwrap(), "-c:v", "copy"];
    made::media("film.mkv", &[&args[..], &["-c:a", "pcm_s16le"]].concat())
}

/// A player of `film` as a server at `addr` sends it, and what it plays its
/// sound to.
fn playing_film(film: &Path, addr: std::net::SocketAddr) -> (Player, Arc<Mixer>) {
    let name = film.file_name().unwrap().to_str().unwrap();
    let source = Source::parse_url(&format!("http://{addr}/{name}")).unwrap();
    let mixer = Mixer::patient(48_000);
    let player = Player::open(source, Some(mixer.clone()), stepped(true, false));
    (player, mixer)
}

/// Play `player` out: the seconds of sound heard till then.
fn played_out(player: &mut Player, mixer: &Mixer) -> f64 {
    let mut heard = 0;
    let ended = play_on(player, Some(mixer), STEP, |player, sound| {
        heard += heard_in(sound);
        player.has_played_out() || player.error().is_some()
    });
    assert_eq!(player.error(), None);
    assert!(ended, "it plays on, at {:?}", player.frame_pts());
    heard as f64 / f64::from(mixer.sample_rate())
}

#[test]
fn a_file_whose_server_says_no_length_plays_once_to_its_end() {
    let film = film();
    let folder = film.parent().unwrap();
    for ends in [Unsized::Chunked, Unsized::Closed] {
        for ranges in [false, true] {
            let case = format!("{ends:?}, ranges {ranges}");
            let (addr, asked) = http::serve_unsized(folder.to_owned(), ends, ranges);
            let (mut player, mixer) = playing_film(&film, addr);
            let heard = played_out(&mut player, &mixer);
            assert!(!player.is_live(), "{case}");
            assert!((heard - 4.0).abs() < 0.1, "{case}: heard {heard} s");
            assert_eq!(asked.lock().unwrap().len(), 1, "{case}: asked for once");
        }
    }
}

/// A server that sends `folder`'s files only whole, their lengths `stated`
/// or not, and what it's asked for.
fn serve_only_whole(folder: &Path, stated: bool) -> (std::net::SocketAddr, http::Asked) {
    if stated {
        http::serve_whole(folder.to_owned())
    } else {
        http::serve_unsized(folder.to_owned(), Unsized::Closed, false)
    }
}

#[test]
fn a_file_whose_server_sends_it_only_whole_plays_whole_again() {
    let film = film();
    for stated in [true, false] {
        let (addr, asked) = serve_only_whole(film.parent().unwrap(), stated);
        let (mut player, mixer) = playing_film(&film, addr);
        for time in ["first", "again", "once more"] {
            let heard = played_out(&mut player, &mixer);
            assert!((heard - 4.0).abs() < 0.1, "{time}: heard {heard} s");
            player.play();
        }
        assert_eq!(asked.lock().unwrap().len(), 1, "it was all kept");
    }
}

#[test]
fn a_file_whose_server_sends_it_only_whole_plays_in_a_loop() {
    let film = film();
    for stated in [true, false] {
        let (addr, _) = serve_only_whole(film.parent().unwrap(), stated);
        let (mut player, mixer) = playing_film(&film, addr);
        player.set_looping(true);
        let (mut heard, mut starts, mut last) = (0, 0, f64::INFINITY);
        // Into its third time.
        let played = play_on(&mut player, Some(&mixer), STEP, |player, sound| {
            let at = player.frame_pts().unwrap_or(last);
            starts += usize::from(at < last);
            last = at;
            if starts < 3 {
                heard += heard_in(sound);
            }
            starts == 3 || player.error().is_some()
        });
        assert!(played, "{:?}, at {last}", player.error());
        let heard = heard as f64 / f64::from(mixer.sample_rate());
        assert!((heard - 8.0).abs() < 0.2, "heard {heard} s in two times");
    }
}

#[test]
fn a_file_whose_server_sends_it_only_whole_is_sought_in() {
    let film = film();
    // Its index at the front, as a server has it.
    let args = ["-i", film.to_str().unwrap(), "-c:v", "copy"];
    let front = ["-c:a", "aac", "-movflags", "+faststart"];
    let mp4 = made::media("film-whole.mp4", &[&args[..], &front[..]].concat());
    for (film, stated) in [(&film, true), (&film, false), (&mp4, true), (&mp4, false)] {
        let (addr, asked) = serve_only_whole(film.parent().unwrap(), stated);
        let (mut player, _) = playing_film(film, addr);
        ticked_till(&mut player, |player| player.is_known());
        for to in [3.0, 0.5, 2.0, 3.4, 0.0] {
            player.seek(Seconds(to));
            let landed = landed(&mut player);
            assert!((landed - to).abs() < 0.05, "{landed}, not {to} in {film:?}");
        }
        assert_eq!(asked.lock().unwrap().len(), 1, "it was all kept");
    }
}

/// It comes again from its start each time.
#[test]
fn a_file_sent_only_whole_plays_on_where_it_broke_off() {
    let film = film();
    let folder = film.parent().unwrap().to_owned();
    let (addr, asked) = http::serve_whole_breaking_off(folder, 1);
    let (mut player, mixer) = playing_film(&film, addr);
    let heard = played_out(&mut player, &mixer);
    assert!((heard - 4.0).abs() < 0.1, "heard {heard} s");
    assert_eq!(asked.lock().unwrap().len(), 2);
}

/// A read given up could not go on, and the file would come again from its
/// start.
#[test]
fn a_seek_lets_a_file_sent_only_whole_come_on() {
    let film = film();
    let (addr, asked, gate) = http::serve_whole_stalling(film.parent().unwrap().to_owned());
    let (mut player, mixer) = playing_film(&film, addr);
    landed(&mut player);
    gate.wait_reached(1);
    let interrupting = |player: &Player| player.shared().seeks_interrupting();
    let waits = |player: &Player| player.shared().seeks_waiting() + interrupting(player) > 0;
    // Again till it has read all that came, and waits for more.
    while !waits(&player) {
        player.seek(Seconds(0.0));
        ticked_till(&mut player, |player| {
            waits(player) || !player.is_buffering()
        });
    }
    gate.open();
    assert!(landed(&mut player).abs() < 0.05);
    let heard = played_out(&mut player, &mixer);
    assert!((heard - 4.0).abs() < 0.1, "heard {heard} s");
    assert_eq!(interrupting(&player), 0);
    assert_eq!(asked.lock().unwrap().len(), 1);
}

/// An FLV file says it only in its first packets.
#[test]
fn a_file_that_says_late_how_long_it_is_ends_once_too() {
    let stream = stream_media().join("stream.ts");
    let film = made::media("film.flv", &["-i", stream.to_str().unwrap(), "-c", "copy"]);
    let folder = film.parent().unwrap().to_owned();
    let (addr, asked) = http::serve_unsized(folder, Unsized::Closed, false);
    let (mut player, mixer) = playing_film(&film, addr);
    let heard = played_out(&mut player, &mixer);
    assert!((heard - 4.0).abs() < 0.1, "heard {heard} s");
    assert_eq!(asked.lock().unwrap().len(), 1, "asked for once");
}

/// Nothing tells it from one that ended.
#[test]
fn a_file_of_no_length_that_breaks_off_plays_to_there() {
    let film = film();
    let folder = film.parent().unwrap().to_owned();
    let (addr, asked) = http::serve_unsized(folder, Unsized::BrokenOff, false);
    let (mut player, mixer) = playing_film(&film, addr);
    let heard = played_out(&mut player, &mixer);
    assert!((1.0..3.0).contains(&heard), "heard {heard} s");
    assert_eq!(asked.lock().unwrap().len(), 1);
}

#[test]
fn a_file_whose_server_says_its_length_plays_on_where_it_broke_off() {
    let film = film();
    let length = fs::metadata(&film).unwrap().len() as usize;
    let (addr, asked) = http::serve_breaking_off(film.clone(), 0.5);
    let (mut player, mixer) = playing_film(&film, addr);
    let heard = played_out(&mut player, &mixer);
    assert!((heard - 4.0).abs() < 0.1, "heard {heard} s");
    let asked = asked.lock().unwrap();
    assert!(asked.contains(&(length / 2)), "{length} bytes: {asked:?}");
}

/// Neither its server nor the stream itself says how long it is.
#[test]
fn a_live_stream_that_breaks_off_plays_on_once_it_is_connected_again() {
    let stream = fs::read(stream_media().join("stream.ts")).unwrap();
    // Between two of its packets, each of 188 bytes.
    let (first, rest) = stream.split_at(stream.len() / 188 / 2 * 188);
    let addr = http::serve_live_parts(vec![first.to_vec(), rest.to_vec()]);
    let source = Source::parse_url(&format!("http://{addr}/live.ts")).unwrap();
    let mut player = Player::open(source, None, stepped(true, false));
    started(&mut player);
    played_to(&mut player, 3.0);
    assert!(player.is_live());
}

#[test]
fn a_live_stream_its_server_keeps_nothing_of_seeks_back_as_far_as_is_recorded() {
    // About a second and a half of its 4.
    let mut player = playing_live_ts_recording(64 * 1024);
    assert!(player.seeks_back());
    played_to(&mut player, 3.0);
    player.seek(Seconds(-100.0));
    // Its oldest keyframe kept is the one at 3 seconds, once the test
    // takes long enough to get here.
    let oldest = landed_live(&mut player);
    assert!(oldest > 1.0, "the oldest kept, not {oldest}");
}

#[test]
fn a_live_stream_its_server_keeps_nothing_of_sent_live_near_its_end_plays_once_it_has_waited() {
    let mut player = playing_live_ts();
    // Its last keyframe, a second before its end, read.
    played_to(&mut player, 3.0);
    player.seek(Seconds(1.0));
    landed(&mut player);
    // At its newest keyframe, it can't read a second ahead of it.
    player.seek(Seconds(100.0));
    assert!(player.is_buffering());
    let live = landed_live(&mut player);
    assert!((live - 3.0).abs() < 0.01, "its last keyframe, not {live}");
    assert!(player.behind_live().unwrap() < LIVE_NEAR);
}

#[test]
fn a_live_stream_its_server_keeps_nothing_of_isnt_seeked_back_where_none_is_recorded() {
    let player = playing_live_ts_recording(0);
    assert!(!player.seeks_back());
}

/// Play `player` on until it shows `time` or later; where it shows.
#[track_caller]
fn played_to(player: &mut Player, time: f64) -> f64 {
    let played = play_on(player, None, FRAME, |player, _| {
        player.frame_pts().is_some_and(|pts| pts >= time)
    });
    assert!(played, "{:?}, at {:?}", player.error(), player.frame_pts());
    player.frame_pts().unwrap()
}

#[test]
fn a_live_stream_its_server_keeps_nothing_of_seeks_back_in_its_recording() {
    let mut player = playing_live_ts();
    let opened = player.frame_pts().unwrap();
    assert!(
        opened.abs() < 0.1,
        "its time starts where it opened, not {opened}"
    );
    played_to(&mut player, 1.5);

    player.seek(Seconds(0.5));
    let back = landed(&mut player);
    assert!(
        (back - 0.5).abs() < 0.1,
        "where it was asked to, not {back}"
    );
    assert!(player.behind_live().unwrap() > 0.4);

    // No further back than it was recorded: where it lands, it says.
    player.seek(Seconds(-100.0));
    let first = landed(&mut player);
    assert!((first - opened).abs() < 0.1, "where it opened, not {first}");
    assert!(
        (player.position() - first).abs() < 0.3,
        "at {}",
        player.position()
    );

    // Past the live edge, it's live again: at the newest keyframe.
    played_to(&mut player, 0.5);
    player.seek(Seconds(100.0));
    assert!(player.is_buffering());
    let live = landed_live(&mut player);
    assert!(live >= 1.0, "a keyframe a second on or more, not {live}");
    assert!(player.behind_live().unwrap() < LIVE_NEAR);
}

#[test]
fn a_live_stream_its_server_keeps_nothing_of_pauses_where_it_is() {
    let mut player = playing_live_ts();
    played_to(&mut player, 1.0);
    player.seek(Seconds(0.5));
    let back = landed(&mut player);
    player.pause();
    // While it's paused, the stream goes on, recorded.
    time_of(&player).step(Duration::from_millis(1500));
    player.play();
    assert!(!player.is_buffering(), "it plays on as it was");
    let on = landed(&mut player);
    assert!(on - back < 0.2, "from {back}, not {on}");
    assert!(player.behind_live().unwrap() > 1.5);
    played_to(&mut player, back + 1.0);
}

/// Red, on the left of the pictures made here, and blue, on their right.
const RED: [u8; 3] = [0xc0, 0x40, 0x40];
const BLUE: [u8; 3] = [0x40, 0x40, 0xc0];

/// ffmpeg's lavfi input of `seconds` of pictures `size` across, red on
/// their left and blue on their right, at `rate` frames a second.
fn halves(size: &str, rate: &str, seconds: &str) -> String {
    format!(
        "color=c=0xc04040:s={size}:r={rate}:d={seconds},\
         drawbox=x=iw/2:y=0:w=iw/2:h=ih:c=0x4040c0:t=fill"
    )
}

/// A second's tone at `rate` samples a second, as a lavfi input.
fn tone(rate: u32) -> String {
    format!("sine=frequency=440:sample_rate={rate}:duration=1")
}

/// `name`, made of a second of `halves` of `size` at 25 frames a second,
/// with a tone beside it if `sound`, encoded as `how` says.
fn made_as(name: &str, size: &str, sound: bool, how: &str) -> PathBuf {
    let picture = halves(size, "25", "1");
    let tone = tone(48_000);
    let mut args = vec!["-f", "lavfi", "-i", &picture];
    if sound {
        args.extend(["-f", "lavfi", "-i", &tone]);
    }
    args.extend(how.split(' '));
    made::media(&format!("kinds/{name}"), &args)
}

/// What a player showed and heard of a file, played to its end.
struct Played {
    info: Arc<MediaInfo>,
    /// The times of the frames shown, in order.
    shown: Vec<f64>,
    /// Frames of sound heard on the left and on the right.
    heard: [usize; 2],
    /// The first picture shown.
    first: Option<Still>,
}

/// `path` played to its end, its sound heard as it plays.
fn played(path: &Path) -> Played {
    played_at(path, 1.0)
}

/// `path` played to its end at `speed`, a `STEP` of its time at a time,
/// its sound heard as it plays.
fn played_at(path: &Path, speed: f64) -> Played {
    let mixer = Mixer::patient(48_000);
    let source = Source::File(path.to_owned());
    let mut player = Player::open(source, Some(mixer.clone()), stepped(true, false));
    player.set_speed(speed);
    let (mut shown, mut heard, mut first) = (Vec::new(), [0; 2], None);
    let played_out = play_on(&mut player, Some(&mixer), STEP, |player, sound| {
        if let Some(error) = player.error() {
            panic!("{}: {error}", path.display());
        }
        for frame in sound {
            for (side, sample) in frame.iter().enumerate() {
                heard[side] += usize::from(sample.abs() > 1e-6);
            }
        }
        if let Some(pts) = player.frame_pts()
            && shown.last() != Some(&pts)
        {
            shown.push(pts);
            if first.is_none() {
                let picture = player.frame().unwrap();
                first =
                    Some(still::shown(&picture, crate::picture::Look::default(), false).unwrap());
            }
        }
        player.has_played_out()
    });
    assert!(played_out, "{} played on", path.display());
    Played {
        info: player.info().unwrap(),
        shown,
        heard,
        first,
    }
}

/// The colour of `still`, 8 bits a channel, on average from `left` to
/// `right` of its width (as fractions of it), down its middle half.
fn colour(still: &Still, (left, right): (f64, f64)) -> [f64; 3] {
    let (width, height) = (still.width as usize, still.height as usize);
    let columns = (width as f64 * left) as usize..(width as f64 * right) as usize;
    let rows = height / 4..height * 3 / 4;
    let mut sum = [0.0; 3];
    for y in rows.clone() {
        for x in columns.clone() {
            for (sum, sample) in sum.iter_mut().zip(still.pixels[y * width + x]) {
                *sum += f64::from(sample) / 257.0;
            }
        }
    }
    sum.map(|sum| sum / (rows.len() * columns.len()) as f64)
}

/// `played` of `name` showed its pictures as made: `size`, red on their
/// left and blue on their right, frames from the first to the last; and
/// played its sound on both sides, if `sound`.
fn shows_as_made(name: &str, played: &Played, size: (u32, u32), sound: bool) {
    assert_eq!(played.info.video_size, Some(size), "{name}");
    let first = played.first.as_ref().unwrap();
    assert_eq!((first.width, first.height), size, "{name}: shown");
    for (part, made) in [((0.125, 0.375), RED), ((0.625, 0.875), BLUE)] {
        let shown = colour(first, part);
        assert!(
            shown
                .iter()
                .zip(made)
                .all(|(a, b)| (a - f64::from(b)).abs() < 12.0),
            "{name}: {shown:?}, made {made:?}"
        );
    }
    let shown = &played.shown;
    assert!(shown[0] < 0.05, "{name}: first shown at {}", shown[0]);
    assert!(shown.is_sorted(), "{name}: {shown:?}");
    let last = shown.last().unwrap();
    assert!(*last > 0.9, "{name}: last shown at {last}");
    assert_eq!(played.info.has_audio, sound, "{name}");
    if sound {
        let [left, right] = played.heard;
        assert!(
            left > 24_000 && right > 24_000,
            "{name}: heard {left}, {right}"
        );
    }
}

/// Each `kinds` (its name, its size, whether it has sound, and how it's
/// encoded) made, played and shown as made, at once.
fn play_each(kinds: &[(&str, &str, bool, &str)]) {
    std::thread::scope(|scope| {
        for &(name, size, sound, how) in kinds {
            scope.spawn(move || {
                let played = played(&made_as(name, size, sound, how));
                // Shown a pixel smaller where it's odd, to keep it even.
                let even = |side: &str| side.parse::<u32>().unwrap() & !1;
                let (width, height) = size.split_once('x').unwrap();
                shows_as_made(name, &played, (even(width), even(height)), sound);
            });
        }
    });
}

/// Video of each codec plays, in the containers it comes in, its sound
/// with it.
#[test]
fn plays_video_of_each_codec() {
    play_each(&[
        ("vp8.webm", "160x120", true, "-c:v libvpx -c:a libopus"),
        ("vp9.webm", "160x120", true, "-c:v libvpx-vp9 -c:a libopus"),
        ("av1.webm", "160x120", true, "-c:v libsvtav1 -c:a libopus"),
        (
            "hevc.mkv",
            "160x120",
            true,
            "-c:v libx265 -x265-params log-level=error -c:a aac",
        ),
        (
            "hevc.ts",
            "160x120",
            true,
            "-c:v libx265 -x265-params log-level=error -c:a ac3 -ac 6",
        ),
        ("h264.mov", "160x120", true, "-c:v libx264 -c:a aac"),
        (
            "mpeg4.avi",
            "160x120",
            true,
            "-c:v mpeg4 -vtag xvid -c:a libmp3lame",
        ),
        ("mpeg1.mpg", "160x120", true, "-c:v mpeg1video -c:a mp2"),
        (
            "mpeg2.m2ts",
            "160x120",
            true,
            "-c:v mpeg2video -c:a mp2 -mpegts_m2ts_mode 1",
        ),
        (
            "mjpeg.mov",
            "160x120",
            true,
            "-c:v mjpeg -pix_fmt yuvj422p -c:a pcm_s16le",
        ),
        (
            "prores.mov",
            "160x120",
            true,
            "-c:v prores_ks -profile:v 2 -c:a pcm_s24le",
        ),
        (
            "dnxhr.mxf",
            "256x144",
            false,
            // Tagged BT.709, as DNxHR is.
            "-vf scale=in_color_matrix=bt601:out_color_matrix=bt709 \
             -c:v dnxhd -profile:v dnxhr_lb -pix_fmt yuv422p",
        ),
        // Its pictures say their pixels are 12:11, as H.263's are; its
        // container, square.
        ("h263.3gp", "176x144", true, "-c:v h263 -c:a aac -ac 1"),
        (
            "flv1.flv",
            "160x120",
            true,
            "-c:v flv -c:a libmp3lame -ar 44100",
        ),
        ("wmv2.wmv", "160x120", true, "-c:v wmv2 -c:a wmav2"),
    ]);
}

/// Video of each depth and chroma plays in its colours: 10 and 12 bits,
/// 4:2:2 and 4:4:4 (at an odd size), with alpha, and interlaced.
#[test]
fn plays_video_of_each_depth_and_chroma() {
    play_each(&[
        (
            "h264-10.mp4",
            "160x120",
            false,
            "-c:v libx264 -pix_fmt yuv420p10le",
        ),
        (
            "h264-422.mkv",
            "160x120",
            false,
            "-c:v libx264 -pix_fmt yuv422p",
        ),
        (
            "h264-444.mkv",
            "159x119",
            false,
            "-c:v libx264 -pix_fmt yuv444p",
        ),
        (
            "hevc-12.mkv",
            "160x120",
            false,
            "-c:v libx265 -pix_fmt yuv420p12le -x265-params log-level=error",
        ),
        (
            "hevc-422.mkv",
            "160x120",
            false,
            "-c:v libx265 -pix_fmt yuv422p10le -x265-params log-level=error",
        ),
        (
            "vp9-10.webm",
            "160x120",
            false,
            "-c:v libvpx-vp9 -pix_fmt yuv420p10le",
        ),
        (
            "vp9-444.webm",
            "160x120",
            false,
            "-c:v libvpx-vp9 -pix_fmt yuv444p",
        ),
        (
            "av1-10.mkv",
            "160x120",
            false,
            "-c:v libsvtav1 -pix_fmt yuv420p10le",
        ),
        (
            "prores-4444.mov",
            "160x120",
            false,
            "-c:v prores_ks -profile:v 4 -pix_fmt yuva444p10le",
        ),
        (
            "interlaced.ts",
            "160x120",
            true,
            "-c:v libx264 -flags +ildct+ilme -x264opts tff=1 -c:a ac3",
        ),
    ]);
}

/// Pictures show at the shape of their pixels: as the pictures give it
/// or, over that, as their container does; and at 4K, as they are.
#[test]
fn shows_pictures_at_the_shape_of_their_pixels() {
    // 4:3 pixels, as the H.264 stream says, in MPEG-TS, which says nothing
    // of them.
    let wide = made_as("sar.ts", "160x120", false, "-vf setsar=4/3 -c:v libx264");
    // 3:2 ones, as the Matroska file says over them.
    let wider = made::media(
        "kinds/aspect.mkv",
        &["-i", wide.to_str().unwrap(), "-c", "copy", "-aspect", "2:1"],
    );
    // Untagged, as BT.709, which pictures this big are taken to be.
    let big = made_as(
        "4k.mp4",
        "3840x2160",
        false,
        "-vf scale=in_color_matrix=bt601:out_color_matrix=bt709 -c:v libx264 -preset ultrafast",
    );
    for (path, size) in [(wide, (212, 120)), (wider, (240, 120)), (big, (3840, 2160))] {
        let name = path.file_name().unwrap().to_string_lossy();
        shows_as_made(&name, &played(&path), size, false);
    }
}

/// A picture source of `halves` at `rate` frames a second, and then
/// `filters`, for a second.
fn timed(name: &str, rate: &str, filters: &str, how: &str) -> PathBuf {
    let picture = format!("{}{filters}", halves("160x120", rate, "1"));
    let mut args = vec!["-f", "lavfi", "-i", &picture, "-c:v", "libx264"];
    args.extend(how.split(' ').filter(|arg| !arg.is_empty()));
    made::media(&format!("kinds/{name}"), &args)
}

/// Frames show at the times their file gives them: NTSC's 24000 every
/// 1001 seconds, 120 a second, and at a rate that changes.
#[test]
fn shows_frames_at_the_times_their_file_gives() {
    for (name, rate, every) in [
        ("ntsc.mp4", "24000/1001", 1001.0 / 24000.0),
        ("120.mp4", "120", 1.0 / 120.0),
    ] {
        let played = played(&timed(name, rate, "", ""));
        let fps = played.info.frame_rate.unwrap();
        assert!((fps * every - 1.0).abs() < 1e-6, "{name}: {fps} a second");
        for pts in &played.shown {
            let frames = pts / every;
            assert!(
                (frames - frames.round()).abs() < 0.01,
                "{name}: a frame at {pts}"
            );
        }
        let all = (1.0 / every) as usize;
        assert!(played.shown.len() > all / 2, "{name}: {:?}", played.shown);
    }
    // Every frame of the first fifth of a second at 50 a second, then
    // every other.
    let played = played(&timed(
        "vfr.mkv",
        "50",
        ",select='lt(n,10)+not(mod(n,2))'",
        "-fps_mode vfr",
    ));
    for pts in &played.shown {
        let frame = (pts * 50.0).round() as u32;
        assert!(
            (pts * 50.0 - f64::from(frame)).abs() < 0.05,
            "a frame at {pts}"
        );
        assert!(
            frame < 10 || frame.is_multiple_of(2),
            "a frame left out, at {pts}"
        );
    }
    let first = played.shown.iter().filter(|&&pts| pts < 0.19).count();
    assert!(first > 5, "{:?}", played.shown);
}

/// `name`, a second's tone at `rate`, encoded as `how` says.
fn sound_as(name: &str, rate: u32, how: &str) -> PathBuf {
    let tone = tone(rate);
    let mut args = vec!["-f", "lavfi", "-i", &tone];
    args.extend(how.split(' '));
    made::media(&format!("kinds/{name}"), &args)
}

/// `path` played as a sound of `channels` at `rate`, heard on both sides
/// for most of `seconds`.
fn heard_as_made(path: &Path, rate: u32, channels: u16, seconds: f64) {
    let name = path.file_name().unwrap().to_string_lossy();
    let played = played(path);
    let details = played.info.audio_details.clone().unwrap();
    assert_eq!(
        (details.sample_rate, details.channels),
        (rate, channels),
        "{name}"
    );
    let [left, right] = played.heard;
    let most = (seconds * 48_000.0 * 0.75) as usize;
    assert!(left > most && right > most, "{name}: heard {left}, {right}");
}

/// Sound of each codec plays, at its rate and in its container.
#[test]
fn plays_sound_of_each_codec() {
    let kinds: [(&str, u32, u16, &str); 14] = [
        ("mp3.mp3", 44_100, 2, "-ac 2 -c:a libmp3lame"),
        ("mp3-22k.mp3", 22_050, 1, "-c:a libmp3lame"),
        ("vorbis.ogg", 44_100, 2, "-ac 2 -c:a vorbis -strict -2"),
        ("alac.m4a", 44_100, 2, "-ac 2 -c:a alac"),
        ("pcm.aiff", 44_100, 2, "-ac 2 -c:a pcm_s16be"),
        ("s24.wav", 96_000, 1, "-c:a pcm_s24le"),
        ("s32.wav", 192_000, 1, "-c:a pcm_s32le"),
        ("f32.wav", 48_000, 1, "-c:a pcm_f32le"),
        ("u8.wav", 11_025, 1, "-c:a pcm_u8"),
        ("flac.flac", 88_200, 1, "-c:a flac"),
        ("wma.wma", 44_100, 2, "-ac 2 -c:a wmav2"),
        ("wavpack.wv", 44_100, 1, "-c:a wavpack"),
        ("mp2.mp2", 32_000, 1, "-c:a mp2"),
        ("opus.mka", 48_000, 2, "-ac 2 -c:a libopus"),
    ];
    std::thread::scope(|scope| {
        for (name, rate, channels, how) in kinds {
            scope.spawn(move || heard_as_made(&sound_as(name, rate, how), rate, channels, 1.0));
        }
    });
}

/// Played faster, a video whose sound ends a second before its picture
/// plays on to its end, past where its sound does; and a sound is heard
/// to its end.
#[test]
fn played_faster_a_file_plays_out_and_its_sound_is_heard_to_its_end() {
    let picture = halves("160x120", "25", "2");
    let tone = tone(48_000);
    let path = made::media(
        "kinds/sound-ends-first.mkv",
        &[
            "-f",
            "lavfi",
            "-i",
            &picture,
            "-f",
            "lavfi",
            "-i",
            &tone,
            "-c:v",
            "mpeg4",
            "-c:a",
            "pcm_s16le",
        ],
    );
    let played = played_at(&path, 1.5);
    let last = played.shown.last().copied().unwrap_or_default();
    assert!(last > 1.9, "shown up to {last}");

    let played = played_at(&sound_as("f32.wav", 48_000, "-c:a pcm_f32le"), 2.0);
    let [left, right] = played.heard;
    let most = (48_000.0 / 2.0 * 0.99) as usize;
    assert!(left > most && right > most, "heard {left}, {right}");
}

/// A player of `path`, a file no other test plays, playing into `mixer`,
/// if any, at `speed`, its decode thread held as it's to say all of it is
/// queued, and its search for the files beside its file done; and the
/// gate it's held at. That's set while the thread is held once it knows
/// the file, before it reads a packet.
fn held_all_queued(path: &Path, mixer: Option<&Arc<Mixer>>, speed: f64) -> (Player, Arc<Gate>) {
    held_where(path, mixer, speed, Shared::hold_all_queued)
}

/// As `held_all_queued`, its decode thread held where `hold` holds it.
fn held_where(
    path: &Path,
    mixer: Option<&Arc<Mixer>>,
    speed: f64,
    hold: impl FnOnce(&Shared, Arc<Gate>),
) -> (Player, Arc<Gate>) {
    let known = Arc::new(Gate::default());
    (crate::decoder::HELD_KNOWN.lock().unwrap()).push((path.to_owned(), known.clone()));
    let source = Source::File(path.to_owned());
    let mut player = Player::open(source, mixer.cloned(), stepped(true, false));
    player.set_speed(speed);
    known.wait_reached(1);
    let held = Arc::new(Gate::default());
    hold(&player.shared, held.clone());
    known.open();
    held.wait_reached(1);
    searched(&player);
    player.hear();
    (player, held)
}

/// Once the search of `player` for the files beside its file is done, or
/// a test holds it: it goes on on a thread of its own, which on a busy
/// machine can lag well behind, and what's due waits for it, as its
/// decoder wakes to pick its subtitles without it.
fn searched(player: &Player) {
    crate::testing::until(|| player.shared.looked_for_files());
}

/// Play `player` on as `play_on` does, its sound heard as `mixer` mixes
/// it, but only while it has what's due, for 10 seconds of its time at
/// most: whether it came to a step it hasn't what's due for.
fn comes_short(player: &mut Player, mixer: &Mixer) -> bool {
    let time = time_of(player);
    let frames = (STEP.as_secs_f64() * f64::from(mixer.sample_rate())).round() as usize;
    let mut buffer = vec![0.0f32; frames * 2];
    let steps = Duration::from_secs(10).div_duration_f64(STEP).ceil() as usize;
    for _ in 0..steps {
        player.tick();
        if !player.has_what_is_due(STEP) {
            return true;
        }
        mixer.mix(&mut buffer, 0.0, time.now());
        time.step(STEP);
    }
    false
}

/// Each stream said to have ended, a file playing has nothing due till its
/// decoder says all of it is queued, which it plays out by: its time
/// doesn't run on past its end meanwhile, with nothing played out. Paused,
/// its time doesn't move it, and it has what's due.
#[test]
fn a_file_whose_streams_ended_has_what_is_due_once_its_decoder_says_all_is_queued() {
    // Played twice as fast, all of its second is decoded ahead.
    let path = sound_as("held-all-queued.wav", 48_000, "-c:a pcm_f32le");
    let mixer = Mixer::patient(48_000);
    let (mut player, held) = held_all_queued(&path, Some(&mixer), 2.0);
    let ended = player.shared.audio_ended() && !player.shared.eof();
    player.pause();
    let paused = player.has_what_is_due(STEP);
    player.play();
    let short = comes_short(&mut player, &mixer);
    held.open();
    assert!(ended);
    assert!(paused, "paused, it waits on what plays it out");
    assert!(
        short,
        "its time ran on, played out: {}",
        player.has_played_out()
    );
    let played_out = play_on(&mut player, Some(&mixer), STEP, |player, _| {
        player.has_played_out()
    });
    assert!(played_out);
}

/// All of its sound queued, but not its decoder's word that it is, a file
/// playing has what's due for a step that hears less than all of it, not
/// for one that hears all of it: its time moved on, it would play out
/// straight after, or a step later, as soon as its decoder said so. Once
/// said, it has.
#[test]
fn a_file_has_what_is_due_to_hear_all_its_sound_once_its_decoder_says_all_of_it_is_queued() {
    // Its 0.3 s at 96 kHz are 14,400 frames at 48 kHz: as long as a step
    // of 300 ms.
    let fixture = crate::testing::fixture("tune.flac");
    let path = made::in_own_folder(&fixture, "held-sound-queued", &[] as &[(&str, &str)]);
    let mixer = Mixer::patient(48_000);
    let (player, held) = held_where(&path, Some(&mixer), 1.0, Shared::hold_sound_queued);
    let all = Duration::from_millis(300);
    let (queued, ended) = (player.shared.queued_audio(), player.shared.audio_ended());
    let less = player.has_what_is_due(all - STEP);
    let due = player.has_what_is_due(all);
    held.open();
    assert_eq!(queued, all.as_secs_f64());
    assert!(!ended);
    assert!(less, "it hears less than it has");
    assert!(!due, "it hears all of it, not said to be all");
    until(|| player.shared.eof());
    assert!(player.has_what_is_due(all), "said to be all");
}

/// Buffering, a stream plays on by a third of a second of sound, or once
/// its sound is said to be over: with less, not said to be all, it hasn't
/// what's due, though it's more than a step hears. Its time moved on
/// meanwhile, it would buffer for as long as its decoder takes.
#[test]
fn a_stream_buffering_has_what_is_due_once_it_has_what_it_plays_on_by() {
    let path = sound_as("fifth.wav", 48_000, "-t 0.2 -c:a pcm_f32le");
    let folder = path.parent().unwrap().to_path_buf();
    let (addr, served) = http::serve_stalling(folder);
    let source = Source::parse_url(&format!("http://{addr}/fifth.wav")).unwrap();
    let mixer = Mixer::patient(48_000);
    let mut player = Player::open(source, Some(mixer), stepped(true, false));
    let held = Arc::new(Gate::default());
    player.shared.hold_sound_queued(held.clone());
    served.open();
    held.wait_reached(1);
    player.tick();
    let (queued, buffering) = (player.shared.queued_audio(), player.is_buffering());
    let due = player.has_what_is_due(STEP);
    held.open();
    assert_eq!(queued, 0.2);
    assert!(buffering, "it may have more to come");
    assert!(!due, "it buffers till its sound is said to be over");
    until(|| player.shared.eof());
    assert!(player.has_what_is_due(STEP));
    player.tick();
    assert!(!player.is_buffering(), "it plays on by all it has");
}

/// Sought, a player has what's due once frames of the seek are queued,
/// not those of the one before it: with no sound to wait for, its time
/// would run on before the seek is under way.
#[test]
fn sought_a_player_has_what_is_due_once_frames_of_the_seek_are_queued() {
    // Fewer frames than are queued at once: all of them are.
    let picture = halves("160x120", "25", "0.4");
    let path = made::media(
        "kinds/held-sought.mkv",
        &["-f", "lavfi", "-i", &picture, "-c:v", "mpeg4"],
    );
    let (mut player, held) = held_all_queued(&path, None, 1.0);
    let queued = player.queued().len();
    player.seek(Seconds(0.0));
    let due = player.has_what_is_due(FRAME);
    held.open();
    assert_eq!(queued, 10);
    assert!(!due, "it has the frames of the seek before it");
    let landed = landed(&mut player);
    assert!(landed.abs() < 0.01, "at {landed}");
}

/// Surround sound plays mixed down to both sides, its centre on each.
#[test]
fn mixes_surround_sound_down_to_both_sides() {
    let fixtures = crate::testing::fixtures();
    let kinds = [
        // A tone on the centre alone, as ffmpeg spreads one channel.
        (sound_as("aac-5.1.m4a", 48_000, "-ac 6 -c:a aac"), 6, 1.0),
        (sound_as("aac-7.1.m4a", 48_000, "-ac 8 -c:a aac"), 8, 1.0),
        (
            sound_as("opus-5.1.ogg", 48_000, "-ac 6 -c:a libopus"),
            6,
            1.0,
        ),
        (
            sound_as("dts.mka", 48_000, "-ac 6 -c:a dca -strict -2"),
            6,
            1.0,
        ),
        (
            sound_as("truehd.mka", 48_000, "-ac 6 -c:a truehd -strict -2"),
            6,
            1.0,
        ),
        (fixtures.join("clip-sound-ac3.mkv"), 6, 2.0),
        (fixtures.join("clip-sound-eac3.mkv"), 6, 2.0),
    ];
    std::thread::scope(|scope| {
        for (path, channels, seconds) in &kinds {
            scope.spawn(move || heard_as_made(path, 48_000, *channels, *seconds));
        }
    });
}

/// The words of the subtitles showing, run together, and where each goes:
/// its placement, and the line its WebVTT settings give it.
fn words(player: &Player) -> (String, Vec<(Placement, Option<Line>)>) {
    let cues = player.subtitles();
    let texts = cues.iter().flat_map(|cue| &cue.texts);
    let words = texts.clone().map(|text| text.text.as_str()).collect();
    let line = |text: &Text| text.cue_box.and_then(|cue_box| cue_box.line);
    (
        words,
        texts.map(|text| (text.placement, line(text))).collect(),
    )
}

/// What `path` shows half a second in, its first subtitle track picked.
fn shown_half_way(path: &Path) -> (String, Vec<(Placement, Option<Line>)>) {
    let mut player = Player::open(Source::File(path.to_owned()), None, stepped(false, false));
    ticked_till(&mut player, |player| {
        (player.info().is_some() && player.subtitles_settled()) || player.error().is_some()
    });
    let info = player.info().unwrap();
    let track = info.tracks(TrackKind::Subtitle).next().unwrap().index;
    player.select_track(TrackKind::Subtitle, Some(track));
    player.seek(Seconds(0.5));
    ticked_till(&mut player, |player| {
        !words(player).0.is_empty() || player.error().is_some()
    });
    words(&player)
}

const SUBRIP: &str = "1\n00:00:00,200 --> 00:00:00,900\nHello there\n";
const WEBVTT: &str = "WEBVTT\n\n00:00.200 --> 00:00.900 line:0\nHello <b>there</b>\n";
const ASS: &str = "[Script Info]\nScriptType: v4.00+\nPlayResX: 160\nPlayResY: 120\n\n\
    [V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, \
    OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, \
    Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
    Style: Default,Arial,12,&H0000FFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,\
    1,1,0,8,4,4,4,1\n\n\
    [Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n\
    Dialogue: 0,0:00:00.20,0:00:00.90,Default,,0,0,0,,Hello {\\i1}there\n";

/// Subtitles of each kind show their words in their time, where they go:
/// WebVTT beside the video and in Matroska and WebM, MP4's timed text,
/// TTML in MP4, which FFmpeg can't decode, and ASS in Matroska.
#[test]
fn shows_subtitles_of_each_kind() {
    let picture = halves("160x120", "25", "1");
    let with = |name: &str, input: (&str, &str), how: &str| {
        let mut args = vec!["-f", "lavfi", "-i", &picture, "-i", input.0];
        args.extend(how.split(' '));
        made::made_from("ffmpeg", &format!("kinds/{name}"), &[input], &args)
    };
    let beside = made::in_own_folder(
        &made_as("clip.mkv", "160x120", false, "-c:v libx264"),
        "kinds-vtt",
        &[("clip.vtt", WEBVTT)],
    );
    let kinds = [
        (beside, (Placement::Bottom, Some(Line::Rows(0)))),
        (
            with("vtt.mkv", ("s.srt", SUBRIP), "-c:v libx264 -c:s webvtt"),
            (Placement::Bottom, None),
        ),
        (
            with("vtt.webm", ("s.srt", SUBRIP), "-c:v libvpx-vp9 -c:s webvtt"),
            (Placement::Bottom, None),
        ),
        (
            with(
                "timed-text.mp4",
                ("s.srt", SUBRIP),
                "-c:v libx264 -c:s mov_text",
            ),
            (Placement::Bottom, None),
        ),
        (
            with("ttml.mp4", ("s.srt", SUBRIP), "-c:v libx264 -c:s ttml"),
            (Placement::Bottom, None),
        ),
        (
            with("ass.mkv", ("s.ass", ASS), "-c:v libx264 -c:s copy"),
            (Placement::Top, None),
        ),
    ];
    for (path, placement) in kinds {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(
            shown_half_way(&path),
            ("Hello there".to_owned(), vec![placement]),
            "{name}"
        );
    }
}

/// `tracks_media` with a subtitle file beside it, in a folder of `test`'s,
/// paused at `time`, and its subtitle tracks: "Hello there" from 1 to 2.5 s,
/// then "Second line" from 3 s; "Bonjour" and the file's "Guten Tag", as the
/// first line of it.
fn with_three_subtitles(test: &str, time: f64) -> (Player, [usize; 3]) {
    let german = "1\n00:00:01,000 --> 00:00:02,500\nGuten Tag\n";
    let path = made::in_own_folder(&tracks_media(), test, &[("tracks.de.srt", german)]);
    let mut player = Player::open(Source::File(path), None, stepped(false, false));
    ticked_till(&mut player, |player| {
        assert!(player.error().is_none(), "{:?}", player.error());
        player.frame_pts().is_some() && player.subtitles_settled()
    });
    let info = player.info().unwrap();
    let tracks: Vec<_> = (info.tracks(TrackKind::Subtitle))
        .map(|track| track.index)
        .collect();
    player.select_track(TrackKind::Subtitle, None);
    player.seek(Seconds(time));
    ticked_till(&mut player, |player| !player.is_seeking());
    looked_again(&mut player);
    (player, tracks.try_into().unwrap())
}

/// What `player` shows once it has done what it was asked to, with no time
/// gone by.
fn showing(player: &mut Player) -> Vec<String> {
    looked_again(player);
    subtitle_text(player)
}

/// Subtitles picked in the middle of a line show it without a seek, and no
/// more than once, as often as they're picked, other ones or none before
/// them: the video's own, and those of a file beside it.
#[test]
fn subtitles_picked_again_show_the_line_on_now() {
    let (mut player, tracks) = with_three_subtitles("picked-again", 1.5);
    let serial = player.serial();
    let shows = |player: &mut Player, (track, line): (usize, &str), how: &str| {
        player.select_track(TrackKind::Subtitle, Some(track));
        if track == tracks[2] {
            // Once its file is read, on a thread of its own.
            ticked_till(player, |player| subtitle_text(player) == [line]);
        }
        assert_eq!(showing(player), [line], "{how}");
    };
    let lines = ["Hello there", "Bonjour", "Guten Tag"];
    let lines = || tracks.into_iter().zip(lines);
    for time in ["first", "second", "third"] {
        lines().for_each(|line| shows(&mut player, line, &format!("the {time} time")));
    }
    for line in lines() {
        for _ in 0..2 {
            player.select_track(TrackKind::Subtitle, None);
            assert_eq!(showing(&mut player), Vec::<String>::new());
            shows(&mut player, line, "off and on");
        }
    }
    assert_eq!(player.serial(), serial, "it seeked");
}

/// Subtitles picked again between two lines show neither, then the next as
/// it comes, though it was read already the first time.
#[test]
fn subtitles_picked_again_between_two_lines_show_the_next_as_it_comes() {
    let (mut player, [track, other, _]) = with_three_subtitles("picked-between", 2.7);
    let serial = player.serial();
    for pick in [Some(track), Some(other), None, Some(track)] {
        player.select_track(TrackKind::Subtitle, pick);
        assert_eq!(showing(&mut player), Vec::<String>::new());
    }
    player.step_to(Seconds(3.22));
    assert_eq!(showing(&mut player), ["Second line"]);
    assert_eq!(player.serial(), serial, "it seeked");
}

/// Subtitles whose forced events alone show, then all of them again, show the
/// one on now again, without a seek.
#[test]
fn all_events_of_subtitles_show_again_after_the_forced_ones_alone() {
    let path = forced_media();
    let mut player = Player::open(Source::File(path), None, stepped(false, false));
    ticked_till(&mut player, |player| {
        player.frame_pts().is_some() && player.subtitles_settled()
    });
    let info = player.info().unwrap();
    let track = info.tracks(TrackKind::Subtitle).next().unwrap().index;
    player.select_track(TrackKind::Subtitle, Some(track));
    // Within one that isn't forced.
    player.seek(Seconds(1.5));
    ticked_till(&mut player, |player| !player.is_seeking());
    let serial = player.serial();
    let mut shows = |alone| {
        assert!(player.show_forced(alone));
        looked_again(&mut player);
        (player.subtitles().iter()).any(|cue| !cue.bitmaps.is_empty())
    };
    for time in ["first", "second", "third"] {
        assert!(!shows(true), "the {time} time");
        assert!(shows(false), "the {time} time");
    }
    assert_eq!(player.serial(), serial, "it seeked");
}

/// `ASS` with a font of its own, "own" as libass reads it.
fn ass_with_a_font() -> String {
    ASS.replace("[Events]", "[Fonts]\nfontname: own.ttf\n<X>O\n\n[Events]")
}

/// `path` opened as `wanted` wants, half a second in, and the fonts its
/// subtitles have loaded, as they come.
fn with_fonts_loaded(path: &Path, wanted: Wanted) -> (Player, mpsc::Receiver<Vec<Vec<u8>>>) {
    let (loader, loaded) = mpsc::channel();
    let options = stepped(false, false);
    let options = PlayerOptions {
        wanted,
        resources: Resources {
            fonts: Some(Arc::new(loader)),
            ..options.resources
        },
        ..options
    };
    let mut player = Player::open(Source::File(path.to_owned()), None, options);
    ticked_till(&mut player, |player| {
        assert!(player.error().is_none(), "{:?}", player.error());
        player.frame_pts().is_some() && player.subtitles_settled()
    });
    player.seek(Seconds(0.5));
    (player, loaded)
}

/// The fonts of an ASS track and of its file are loaded before a line of it
/// shows, however large they are, and the file's once: it keeps none of them.
/// A track of another kind can't use them, so it loads none.
#[test]
fn an_ass_tracks_fonts_are_loaded_before_its_lines_show_and_its_files_once() {
    let picture = halves("160x120", "25", "1");
    let plain = SUBRIP.replace("Hello there", "Plain");
    let (ass, large) = (ass_with_a_font(), "font".repeat(8 << 20));
    let inputs = [("s.ass", &ass), ("s.srt", &plain), ("large.ttf", &large)];
    let args = "-i s.ass -i s.srt -attach large.ttf -metadata:s:t mimetype=font/ttf \
                -map 0 -map 1 -map 2 -metadata:s:s:0 language=eng \
                -metadata:s:s:1 language=ger -disposition:s 0 -c:v libx264 -c:s copy";
    let args: Vec<_> = (["-f", "lavfi", "-i", &picture].into_iter())
        .chain(args.split_whitespace())
        .collect();
    let path = made::made_from("ffmpeg", "fonts.mkv", &inputs, &args);
    let own = || b"own".to_vec();

    let (mut player, loaded) = with_fonts_loaded(&path, Wanted::default());
    let info = player.info().unwrap();
    let tracks: Vec<_> = (info.tracks(TrackKind::Subtitle))
        .map(|track| track.index)
        .collect();
    let mut show = |track, line: &str| {
        player.select_track(TrackKind::Subtitle, Some(track));
        ticked_till(&mut player, |player| words(player).0 == line);
        loaded.try_iter().collect::<Vec<_>>()
    };
    assert!(show(tracks[1], "Plain").is_empty());
    let all = [vec![own(), large.clone().into_bytes()]];
    assert!(show(tracks[0], "Hello there") == all, "its own, its file's");
    assert!(show(tracks[1], "Plain").is_empty());
    assert!(show(tracks[0], "Hello there") == [[own()]], "its own again");

    // The same where they show from the start: picked once the files beside
    // it are found, and picked as it opens, where it waits for a sound file.
    let sound = Added {
        path: crate::testing::fixture("tone.m4a"),
        kind: AddedKind::Audio,
    };
    for added in [Vec::new(), vec![sound]] {
        let how = format!("from the start, with {added:?}");
        let english = Wanted {
            subtitle_languages: vec!["en".to_owned()],
            added,
            ..Wanted::default()
        };
        let (mut player, loaded) = with_fonts_loaded(&path, english);
        ticked_till(&mut player, |player| words(player).0 == "Hello there");
        assert!(loaded.try_iter().collect::<Vec<_>>() == all, "{how}");
    }
}

/// So are those of an ASS file beside a video, which a thread of its own
/// reads.
#[test]
fn an_ass_files_fonts_are_loaded_before_its_lines_show() {
    let path = made::in_own_folder(
        &made_as("clip.mkv", "160x120", false, "-c:v libx264"),
        "fonts-ass",
        &[("clip.ass", ass_with_a_font())],
    );
    let (mut player, loaded) = with_fonts_loaded(&path, Wanted::default());
    ticked_till(&mut player, |player| {
        (player.info().unwrap().tracks(TrackKind::Subtitle)).count() == 1
    });
    let info = player.info().unwrap();
    let track = info.tracks(TrackKind::Subtitle).next().unwrap().index;
    player.select_track(TrackKind::Subtitle, Some(track));
    ticked_till(&mut player, |player| words(player).0 == "Hello there");
    assert_eq!(loaded.try_iter().collect::<Vec<_>>(), [[b"own".to_vec()]]);
}

/// DVB's bitmap subtitles, as broadcast in MPEG-TS, show where they're
/// drawn: those of `clip-dvdsub.mkv`, 80×16 at (40, 96) or (40, 8) of
/// 160×120.
#[test]
fn shows_dvb_subtitles() {
    let dvd = crate::testing::fixture("clip-dvdsub.mkv");
    let path = made::media(
        "kinds/dvb.ts",
        &[
            "-i",
            dvd.to_str().unwrap(),
            "-map",
            "0:v",
            "-map",
            "0:s",
            "-c:v",
            "libx264",
            "-c:s",
            "dvbsub",
        ],
    );
    let mut player = Player::open(Source::File(path), None, stepped(true, false));
    let mut rect = None;
    let shown = play_on(&mut player, None, FRAME, |player, _| {
        if let Some(info) = player.info()
            && info.subtitle_track.is_none()
        {
            let track = info.tracks(TrackKind::Subtitle).next().unwrap().index;
            player.select_track(TrackKind::Subtitle, Some(track));
        }
        let cues = player.subtitles();
        rect = cues
            .iter()
            .flat_map(|cue| &cue.bitmaps)
            .map(|b| b.rect)
            .next();
        rect.is_some()
    });
    assert!(shown, "no bitmap subtitle: {:?}", player.error());
    let rect = rect.unwrap();
    let at = |top: f32| {
        let placed = [40. / 160., top / 120., 80. / 160., 16. / 120.];
        rect.iter().zip(placed).all(|(a, b)| (a - b).abs() < 1e-3)
    };
    assert!(at(96.) || at(8.), "at {rect:?}");
}

/// The HLS of `stream_media`'s stream in fragmented MP4 segments, in
/// `hls-fmp4/` of the folder it returns.
fn fragmented_hls() -> PathBuf {
    let dir = stream_media();
    let ts = dir.join("stream.ts");
    let hls = [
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
        "-hls_segment_type",
        "fmp4",
        // From ADTS, as MPEG-TS has it, to MP4's own.
        "-bsf:a",
        "aac_adtstoasc",
    ];
    made::made_in(&dir, "hls-fmp4", &format!("{hls:?}"), |into| {
        fs::create_dir(into).map_err(|err| err.to_string())?;
        let status = crate::testing::ffmpeg()
            .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
            .arg(&ts)
            .args(hls)
            .arg("-hls_segment_filename")
            .arg(into.join("segment%d.m4s"))
            .arg(into.join("vod.m3u8"))
            .status()
            .map_err(|err| err.to_string())?;
        status
            .success()
            .then_some(())
            .ok_or_else(|| "ffmpeg couldn't make the HLS of fragmented MP4".to_owned())
    });
    dir
}

/// HLS of fragmented MP4 segments plays and seeks, as of MPEG-TS ones.
#[test]
fn plays_and_seeks_hls_of_fragmented_mp4() {
    let addr = http::serve(fragmented_hls(), None);
    let source = Source::parse_url(&format!("http://{addr}/hls-fmp4/vod.m3u8")).unwrap();
    let mixer = Some(Mixer::detached(48_000));
    let mut player = Player::open(source, mixer, stepped(false, false));
    landed(&mut player);
    let info = player.info().unwrap();
    assert!(!info.live, "{info:?}");
    assert!(info.has_audio, "{info:?}");
    assert!((info.duration.unwrap() - 4.0).abs() < 0.2, "{info:?}");
    player.seek(Seconds(2.5));
    let landed = landed(&mut player);
    assert!((landed - 2.5).abs() < 0.045, "seek landed on {landed}");
}

/// HLS of fragmented MP4 saved on disk plays and seeks, Plays reading its
/// playlist, map and segments from disk.
#[test]
fn plays_and_seeks_hls_of_fragmented_mp4_on_disk() {
    let list = fragmented_hls().join("hls-fmp4/vod.m3u8");
    let mixer = Some(Mixer::detached(48_000));
    let mut player = Player::open(Source::File(list), mixer, stepped(false, false));
    landed(&mut player);
    assert_eq!(player.error(), None);
    let info = player.info().unwrap();
    assert!(!info.live, "{info:?}");
    assert!(info.has_audio, "{info:?}");
    assert!((info.duration.unwrap() - 4.0).abs() < 0.2, "{info:?}");
    player.seek(Seconds(2.5));
    let landed = landed(&mut player);
    assert!((landed - 2.5).abs() < 0.045, "seek landed on {landed}");
}

/// A player set to play that fails plays no more: it isn't playing,
/// though it was set to.
#[test]
fn a_player_that_fails_while_set_to_play_isnt_playing() {
    let mut player = Player::open(
        Source::File(crate::testing::fixture("clip.mp4")),
        None,
        stepped(true, false),
    );
    ticked_till(&mut player, |player| {
        player.has_started() || player.error().is_some()
    });
    assert!(player.has_started(), "it plays: {:?}", player.error());
    assert!(player.is_playing() && !player.failed_playing());
    player.fail("the drive went".to_owned());
    assert!(!player.is_playing() && player.failed_playing());
    player.pause();
    assert!(!player.is_playing() && !player.failed_playing());
}

#[test]
fn a_player_played_out_isnt_once_moved_anywhere() {
    let mut player = Player::open(
        Source::File(crate::testing::fixture("clip.mp4")),
        None,
        stepped(true, false),
    );
    let played_out =
        |player: &mut Player| play_on(player, None, STEP, |player, _| player.has_played_out());
    ticked_till(&mut player, |player| {
        player.is_known() || player.error().is_some()
    });
    assert!(player.is_known(), "{:?}", player.error());
    let end = player.duration().unwrap();
    player.seek(Seconds(end - 0.1));
    assert!(played_out(&mut player), "{:?}", player.error());

    player.scrub(Seconds(end / 2.0));
    assert!(
        !player.has_played_out() && !player.is_buffering(),
        "scrubbed"
    );
    player.seek(Seconds(end - 0.1));
    player.play();
    assert!(played_out(&mut player), "played out again");
    player.seek(Seconds(end));
    assert!(
        !player.has_played_out() && player.is_buffering(),
        "sought to its end"
    );
    landed(&mut player);
    assert!(!player.has_played_out(), "landed at its end");
}

/// A frame at `pts`, its picture a single pixel.
fn frame_at(pts: f64) -> VideoFrame {
    let pixel = image::RgbaImage::new(1, 1);
    let image = RenderImage::new(vec![image::Frame::new(pixel)]);
    VideoFrame {
        pts,
        timestamp: None,
        serial: 1,
        picture: Picture::Image(Arc::new(image)),
        second_field: false,
        lead: false,
    }
}

#[test]
fn frames_passed_over_are_handed_back_to_be_freed_with_the_queue_let_go_of() {
    let times = |frames: &[VideoFrame]| frames.iter().map(|f| f.pts).collect::<Vec<_>>();
    let taking = |scrub, stale, now| {
        let mut frames: VecDeque<_> = (1..=4).map(|n| frame_at(f64::from(n))).collect();
        let mut passed = Vec::new();
        let (next, popped) = take(&mut frames, scrub, stale, now, &mut passed);
        (next.map(|f| f.pts), popped, times(&passed), frames.len())
    };
    assert_eq!(
        taking(None, false, Some(3.5)),
        (Some(3.0), 3, vec![1.0, 2.0], 1),
        "the last due, those before it passed over"
    );
    let scrub = Scrubbed {
        to: 4.0,
        shown: Some(9.0),
    };
    assert_eq!(
        taking(Some(scrub), false, None),
        (Some(4.0), 0, vec![1.0, 2.0, 3.0], 0),
        "the latest, scrubbing"
    );
    assert_eq!(
        taking(None, true, Some(2.0)),
        (Some(2.0), 1, vec![1.0], 2),
        "the first, after a seek, passed over for the one due"
    );
    assert_eq!(taking(None, true, None), (Some(1.0), 0, vec![], 3));
    assert_eq!(taking(None, false, None), (None, 0, vec![], 4));
}

#[test]
fn a_frame_on_a_scrubs_way_shows_only_where_its_nearer_where_it_goes_than_the_frame_shown() {
    let taking = |queued: &[(f64, bool)], to, shown| {
        let mut frames: VecDeque<_> = (queued.iter())
            .map(|&(pts, lead)| VideoFrame {
                second_field: false,
                lead,
                ..frame_at(pts)
            })
            .collect();
        let mut passed = Vec::new();
        let scrub = Some(Scrubbed { to, shown });
        let (next, popped) = take(&mut frames, scrub, false, None, &mut passed);
        let passed: Vec<_> = passed.iter().map(|f| f.pts).collect();
        (next.map(|f| f.pts), popped, passed, frames.len())
    };
    // Gone back from 9 s to 5, its keyframe at 2 s nearer.
    assert_eq!(
        taking(&[(2.0, true)], 5.0, Some(9.0)),
        (Some(2.0), 0, vec![], 0)
    );
    assert_eq!(taking(&[(2.0, true)], 5.0, None), (Some(2.0), 0, vec![], 0));
    // Back a little, from 5.2 s: the frame shown stays till 5's is there.
    assert_eq!(
        taking(&[(2.0, true)], 5.0, Some(5.2)),
        (None, 0, vec![2.0], 0)
    );
    assert_eq!(
        taking(&[(2.0, true)], 5.0, Some(2.0)),
        (None, 0, vec![2.0], 0)
    );
    // A frame of a scrub before, carried over or waited for, nearer, in
    // its place; not one further off, as the frame shown may be a later
    // scrub's, kept.
    assert_eq!(
        taking(&[(5.1, true), (2.0, true)], 5.0, Some(5.3)),
        (Some(5.1), 0, vec![2.0], 0)
    );
    assert_eq!(
        taking(&[(5.3, true), (2.0, true)], 5.0, Some(5.2)),
        (None, 0, vec![5.3, 2.0], 0)
    );
    assert_eq!(
        taking(&[(9.5, true)], 5.0, Some(5.2)),
        (None, 0, vec![9.5], 0)
    );
    // Its own frame, there with them, whatever's shown.
    assert_eq!(
        taking(&[(2.0, true), (5.0, false)], 5.0, Some(5.2)),
        (Some(5.0), 0, vec![2.0], 0)
    );
    assert_eq!(
        taking(&[(4.96, false)], 5.0, Some(5.0)),
        (Some(4.96), 0, vec![], 0)
    );
}

#[test]
fn a_step_takes_the_last_frame_by_its_time_once_the_one_after_is_queued() {
    let times = |frames: &[VideoFrame]| frames.iter().map(|f| f.pts).collect::<Vec<_>>();
    let stepping = |queued: &[f64], time, ended| {
        let mut frames: VecDeque<_> = queued.iter().map(|&pts| frame_at(pts)).collect();
        let mut passed = Vec::new();
        let (next, popped) = take_step(&mut frames, time, ended, &mut passed);
        (next.map(|f| f.pts), popped, times(&passed), frames.len())
    };
    assert_eq!(
        stepping(&[1.0, 2.0, 3.0, 4.0], 2.5, false),
        (Some(2.0), 2, vec![1.0], 2),
        "the last by then, those before it passed over unseen"
    );
    assert_eq!(
        stepping(&[2.5, 3.0], 2.5, false),
        (Some(2.5), 1, vec![], 1),
        "one starting then"
    );
    assert_eq!(
        stepping(&[1.0, 2.0], 2.5, false),
        (None, 1, vec![1.0], 1),
        "the next may be by then too: none yet"
    );
    assert_eq!(
        stepping(&[1.0, 2.0], 2.5, true),
        (Some(2.0), 2, vec![1.0], 0),
        "none is coming"
    );
    assert_eq!(
        stepping(&[3.0, 4.0], 2.5, true),
        (None, 0, vec![], 2),
        "the one on screen is it"
    );
    assert_eq!(stepping(&[], 2.5, true), (None, 0, vec![], 0));
}

/// A step from the frame on screen to frame `to` of a 25 a second file, as
/// a block steps: to its middle.
fn step_to_frame(player: &mut Player, to: i64) -> f64 {
    let time = (to as f64 + 0.5) / 25.0;
    player.step_to(Seconds(time));
    time
}

#[test]
fn a_step_ahead_goes_on_to_the_frame_an_exact_seek_shows_without_a_seek() {
    // Two GOPs, the second from 1 s, with B-frames.
    let fixture = crate::testing::fixture("clip.mp4");
    let mut sought = Player::open(Source::File(fixture.clone()), None, stepped(false, false));
    let mut stepped = Player::open(Source::File(fixture), None, stepped(false, false));
    assert_eq!(shown_till_landed(&mut stepped), [0]);
    assert_eq!(shown_till_landed(&mut sought), [0]);
    let serial = stepped.shared.serial();
    let mut at = 0;
    // A frame at a time, a few at once, and into the next GOP.
    for ahead in [1, 1, 1, 2, 3, 5, 8, 13] {
        let time = step_to_frame(&mut stepped, at + ahead);
        let shown = shown_till_landed(&mut stepped);
        sought.seek(Seconds(time));
        let seek = *shown_till_landed(&mut sought).last().unwrap();
        assert_eq!(shown, [at, seek], "{ahead} on from {at}, as a seek shows");
        assert_eq!(stepped.position(), time, "the clock on its time");
        assert_eq!(stepped.shared.serial(), serial, "no seek, to {seek}");
        at = seek;
    }
    assert_eq!(at, 34);

    // Back, across the GOP's start: at once where the frame was kept on
    // the way, else a seek.
    for to in [33, 25, 24] {
        let time = step_to_frame(&mut stepped, to);
        if !stepped.is_seeking() {
            assert_eq!(frame_number(&stepped), Some(to));
        }
        assert_eq!(*shown_till_landed(&mut stepped).last().unwrap(), to);
        assert_eq!(stepped.position(), time);
    }
    // And on again from there.
    let serial = stepped.shared.serial();
    step_to_frame(&mut stepped, 26);
    assert_eq!(shown_till_landed(&mut stepped), [24, 26]);
    assert_eq!(stepped.shared.serial(), serial);
}

#[test]
fn a_step_far_ahead_or_while_playing_seeks() {
    let fixture = crate::testing::fixture("clip-one-key.mp4");
    let mut player = Player::open(Source::File(fixture), None, stepped(false, false));
    assert_eq!(shown_till_landed(&mut player), [0]);
    // Further than it decodes on to.
    step_to_frame(&mut player, 75);
    assert!(player.is_seeking(), "3 s on");
    assert_eq!(shown_till_landed(&mut player), [0, 75]);

    // Playing, it moves on by its clock: a step goes to its frame all the
    // same.
    player.play();
    let time = step_to_frame(&mut player, 80);
    assert!(player.is_seeking());
    player.pause();
    assert_eq!(*shown_till_landed(&mut player).last().unwrap(), 80);
    assert_eq!(player.position(), time);
}

#[test]
fn the_sound_after_a_step_ahead_is_from_where_it_went() {
    let fixture = crate::testing::fixture("clip.mp4");
    let mixer = Mixer::patient(48_000);
    let mut player = Player::open(
        Source::File(fixture),
        Some(mixer.clone()),
        stepped(false, false),
    );
    assert_eq!(shown_till_landed(&mut player), [0]);
    // What's queued while paused is from where it opened.
    ticked_till(&mut player, |player| player.shared.queued_audio() > 0.5);
    let time = step_to_frame(&mut player, 37);
    assert_eq!(shown_till_landed(&mut player), [0, 37]);

    player.play();
    let mut heard = 0;
    play_on(&mut player, Some(&mixer), STEP, |_, sound| {
        heard += heard_in(sound);
        heard >= 4800
    });
    assert!(heard >= 4800, "heard {heard}");
    let position = player.position();
    assert!(
        (time..time + 1.0).contains(&position),
        "on from {time}, not {position}"
    );
    assert!(player.frame_pts().is_some_and(|pts| pts >= 37.0 / 25.0));
}

/// A player's queue of frames at `times`, its clock held at the first, and
/// what's on screen of it, moving on as frames come due.
fn on_screen_of(times: &[f64]) -> (Shared, OnScreen) {
    let shared = Shared::on(None, 1.0, time_of_its_own());
    shared.queue(times.iter().map(|&pts| frame_at(pts)));
    shared.clock().set(times[0]);
    let on_screen = OnScreen {
        moves: Moves::On,
        ..OnScreen::default()
    };
    (shared, on_screen)
}

/// The time of the frame on screen.
fn on_screen_at(on_screen: &OnScreen) -> Option<f64> {
    on_screen.current().map(|frame| frame.pts)
}

/// Move on between ticks, as a video's layer does, at `time`.
fn moved_between_ticks(shared: &Shared, on_screen: &mut OnScreen, time: f64, at: Instant) {
    shared.clock().set(time);
    let mut passed = Vec::new();
    let moved = on_screen.move_on(shared, &mut passed, None);
    on_screen.note_between_ticks(moved, at);
}

/// A playing player's frames `from` to `to`, `fps` a second from `origin`,
/// each due a quarter of a refresh `hz` a second before a refresh shows.
fn frames_by_refreshes(fps: f64, hz: f64, origin: f64, from: usize, to: usize) -> Vec<VideoFrame> {
    (from..to)
        .map(|frame| frame_at(origin + frame as f64 / fps - 0.25 / hz))
        .collect()
}

/// A playing player, nothing queued yet, and what's on screen of it; when
/// its first refresh shows, and the time its clock reads then.
fn playing_by_refreshes() -> (Shared, OnScreen, Instant, f64) {
    let shared = Shared::on(None, 1.0, time_of_its_own());
    shared.clock().set(0.0);
    shared.clock().start();
    let start = shared.time().now();
    let origin = shared.clock().at(start);
    let on_screen = OnScreen {
        moves: Moves::On,
        ..OnScreen::default()
    };
    (shared, on_screen, start, origin)
}

/// Move on for refresh `refresh`, `hz` a second from `start`, for when it
/// shows, as a video's layer does, the display link saying when, however
/// late or early it asks: the number of the frame on screen then, frames
/// `fps` a second from `origin`.
fn refresh(
    (shared, on_screen): (&Shared, &mut OnScreen),
    (start, origin): (Instant, f64),
    (fps, hz): (f64, f64),
    refresh: usize,
) -> usize {
    let shows_at = start + Duration::from_secs_f64(refresh as f64 / hz);
    on_screen.move_on(shared, &mut Vec::new(), Some(shows_at));
    let pts = on_screen_at(on_screen).expect("a frame on screen");
    ((pts - origin + 0.25 / hz) * fps).round() as usize
}

/// How many refreshes each frame of `shown`, one a refresh, stays up, in
/// turn.
fn refreshes_up(shown: &[usize]) -> Vec<usize> {
    shown.chunk_by(|a, b| a == b).map(<[usize]>::len).collect()
}

/// Frames `fps` a second on a display `hz` times a second, each refresh's
/// picked for when it shows: the frames shown at each of `refreshes`.
fn shown_by_refreshes(fps: f64, hz: f64, refreshes: usize) -> Vec<usize> {
    let (shared, mut on_screen, start, origin) = playing_by_refreshes();
    let count = (refreshes as f64 * fps / hz) as usize + 2;
    shared.queue(frames_by_refreshes(fps, hz, origin, 0, count));
    (0..refreshes)
        .map(|at| refresh((&shared, &mut on_screen), (start, origin), (fps, hz), at))
        .collect()
}

#[test]
fn each_frame_stays_up_two_refreshes_at_60_on_120_however_the_calls_for_them_jitter() {
    let (fps, hz) = (60.0, 120.0);
    let (shared, mut on_screen, _, origin) = playing_by_refreshes();
    shared.queue(frames_by_refreshes(fps, hz, origin, 0, 22));
    // Each called a refresh before it shows, give or take half of one.
    let jitter = [
        0.0, 0.49, -0.49, 0.3, -0.1, 0.45, -0.45, 0.2, -0.3, 0.1, -0.2,
    ];
    let shown: Vec<usize> = (0..40)
        .map(|refresh| {
            let shows = origin + refresh as f64 / hz;
            let called = shows - (1.0 + jitter[refresh % jitter.len()]) / hz;
            shared.clock().set(called);
            let shows_at = shared.time().now() + Duration::from_secs_f64(shows - called);
            on_screen.move_on(&shared, &mut Vec::new(), Some(shows_at));
            let pts = on_screen_at(&on_screen).expect("a frame on screen");
            ((pts - origin + 0.25 / hz) * fps).round() as usize
        })
        .collect();
    assert_eq!(shown, (0..40).map(|at| at / 2).collect::<Vec<_>>());
}

#[test]
fn frames_a_refresh_rate_divides_stay_up_as_many_refreshes_each_however_early_theyre_asked_for() {
    // Asked for one after another at once: only when each shows says.
    let shown = shown_by_refreshes(60.0, 120.0, 40);
    assert_eq!(shown, (0..40).map(|at| at / 2).collect::<Vec<_>>());
    assert!(refreshes_up(&shown).iter().all(|&up| up == 2), "{shown:?}");
    let shown = shown_by_refreshes(30.0, 120.0, 40);
    assert!(refreshes_up(&shown).iter().all(|&up| up == 4), "{shown:?}");
    let shown = shown_by_refreshes(24.0, 120.0, 40);
    assert!(refreshes_up(&shown).iter().all(|&up| up == 5), "{shown:?}");
}

#[test]
fn frames_a_refresh_rate_doesnt_divide_stay_up_as_evenly_as_it_can() {
    let shown = shown_by_refreshes(24.0, 60.0, 60);
    let up = refreshes_up(&shown);
    assert_eq!(up[..up.len() - 1], [3, 2].repeat(12)[..up.len() - 1]);
    // 25 on 60, 2.4 refreshes a frame: each up two refreshes or three,
    // never three twice running, 25 frames a second.
    let shown = shown_by_refreshes(25.0, 60.0, 60);
    let up = refreshes_up(&shown);
    assert_eq!(up.len(), 25, "{shown:?}");
    assert!(up.iter().all(|&up| up == 2 || up == 3), "{up:?}");
    assert!(!up.windows(2).any(|two| two == [3, 3]), "{up:?}");
}

#[test]
fn a_frame_not_ready_by_its_refresh_shows_at_the_next_and_the_cadence_picks_up_again() {
    let (fps, hz) = (60.0, 120.0);
    let (shared, mut on_screen, start, origin) = playing_by_refreshes();
    shared.queue(frames_by_refreshes(fps, hz, origin, 0, 5));
    let at = |on_screen: &mut OnScreen, at| {
        refresh((&shared, on_screen), (start, origin), (fps, hz), at)
    };
    let mut shown: Vec<usize> = (0..=10)
        .map(|refresh| at(&mut on_screen, refresh))
        .collect();
    // Frame 5, due at refresh 10, comes after it.
    shared.queue(frames_by_refreshes(fps, hz, origin, 5, 12));
    shown.extend((11..16).map(|refresh| at(&mut on_screen, refresh)));
    assert_eq!(shown, [0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 4, 5, 6, 6, 7, 7]);
}

#[test]
fn a_frame_ready_once_the_next_is_due_is_passed_over() {
    let (fps, hz) = (60.0, 120.0);
    let (shared, mut on_screen, start, origin) = playing_by_refreshes();
    shared.queue(frames_by_refreshes(fps, hz, origin, 0, 5));
    let mut shown: Vec<usize> = (0..=11)
        .map(|at| refresh((&shared, &mut on_screen), (start, origin), (fps, hz), at))
        .collect();
    // Frame 5, due at refresh 10, comes only after 11, frame 6 due at 12.
    shared.queue(frames_by_refreshes(fps, hz, origin, 5, 12));
    let shows_at = start + Duration::from_secs_f64(12.0 / hz);
    let mut passed = Vec::new();
    let moved = on_screen.move_on(&shared, &mut passed, Some(shows_at));
    assert_eq!(passed.len(), 1, "frame 5, never shown");
    assert_eq!(moved.shown.map(|(_, dropped)| dropped), Some(1));
    shown.extend(
        (13..16).map(|at| refresh((&shared, &mut on_screen), (start, origin), (fps, hz), at)),
    );
    assert_eq!(shown, [0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 4, 4, 6, 7, 7]);
}

#[test]
fn frames_put_on_screen_between_ticks_go_back_to_the_next_tick_the_one_it_drew_retired() {
    let (shared, mut on_screen) = on_screen_of(&[0.0, 0.04, 0.08, 0.12, 0.16]);
    let start = shared.time().now();
    let ticked = on_screen.tick(&shared, &mut Vec::new(), start);
    assert_eq!(on_screen_at(&on_screen), Some(0.0), "the first right away");
    assert!(ticked.retired.is_none(), "nothing was on screen");
    let drawn = on_screen.current().unwrap().picture.id();

    moved_between_ticks(&shared, &mut on_screen, 0.05, start);
    moved_between_ticks(&shared, &mut on_screen, 0.09, start);
    assert_eq!(
        on_screen_at(&on_screen),
        Some(0.08),
        "moved on as each came due"
    );

    shared.clock().set(0.13);
    let ticked = on_screen.tick(&shared, &mut Vec::new(), start);
    assert_eq!(on_screen_at(&on_screen), Some(0.12));
    assert_eq!(
        ticked.retired.map(|picture| picture.id()),
        Some(drawn),
        "the frame the last tick left on screen, which the window drew"
    );
    let lateness: Vec<f64> = ticked.shown.iter().map(|&(_, late, _)| late).collect();
    assert_eq!(lateness.len(), 3, "each frame shown since, for the console");
    assert!(
        lateness.iter().all(|late| (0.0..0.02).contains(late)),
        "{lateness:?}"
    );
    assert!(
        ticked.gone.is_empty(),
        "those taken off between are held a while"
    );
    let gone = on_screen.let_go_of_gone(start + GONE_FOR);
    let gone: Vec<_> = gone.iter().map(Picture::id).collect();
    assert_eq!(gone.len(), 2, "the two the window never drew, let go of");
    assert!(!gone.contains(&drawn));
    assert_eq!(shared.frames().unwrap().len(), 1, "the last, still to come");
}

#[test]
fn moving_on_between_ticks_wakes_the_decoder_for_the_room_it_makes_and_none_waiting_doesnt() {
    let (shared, mut on_screen) = on_screen_of(&[0.0, 0.04, 0.08]);
    let start = shared.time().now();
    on_screen.tick(&shared, &mut Vec::new(), start);
    shared.rang();
    moved_between_ticks(&shared, &mut on_screen, 0.02, start);
    assert!(!shared.rang(), "nothing came due, so no room made");
    moved_between_ticks(&shared, &mut on_screen, 0.05, start);
    assert!(
        shared.rang(),
        "a frame taken off the queue, room for another"
    );
}

#[test]
fn nothing_moves_on_between_ticks_paused_or_for_a_seek_not_yet_queued() {
    let (shared, mut on_screen) = on_screen_of(&[0.0, 0.04, 0.08]);
    let now = shared.time().now();
    on_screen.tick(&shared, &mut Vec::new(), now);
    on_screen.moves = Moves::Still;
    moved_between_ticks(&shared, &mut on_screen, 0.09, now);
    assert_eq!(on_screen_at(&on_screen), Some(0.0), "paused, nothing's due");
    assert!(on_screen.retired.is_none() && on_screen.shown.is_empty());

    on_screen.scrubbing = true;
    moved_between_ticks(&shared, &mut on_screen, 0.0, now);
    assert_eq!(
        on_screen_at(&on_screen),
        Some(0.08),
        "a scrub shows its latest"
    );
    assert!(on_screen.shown.is_empty(), "not shown as it came due");

    // A seek whose queue isn't started yet: the frame from before it stays.
    on_screen.scrubbing = false;
    on_screen.moves = Moves::On;
    shared.new_serial();
    let mut passed = Vec::new();
    let moved = on_screen.move_on(&shared, &mut passed, None);
    assert!(moved.off.is_none() && moved.queued.is_none() && passed.is_empty());
    assert_eq!(on_screen_at(&on_screen), Some(0.08));
}

#[test]
fn a_skip_landing_short_of_where_it_was_asked_plays_from_where_it_landed_between_ticks() {
    let (shared, mut on_screen) = on_screen_of(&[1.0, 1.04, 1.08, 1.12]);
    // Asked for 1.1, it landed on the keyframe at 1.0.
    shared.clock().set(1.1);
    shared.land(1.0);
    let mut passed = Vec::new();
    let moved = on_screen.move_on(&shared, &mut passed, None);
    assert_eq!(on_screen_at(&on_screen), Some(1.0), "from where it landed");
    assert!(
        passed.is_empty(),
        "none passed over for being due by where it was asked"
    );
    assert!(moved.off.is_none());
    assert!((shared.clock().now() - 1.0).abs() < 1e-9);
}

#[test]
fn frames_shown_between_ticks_are_noted_so_far_only_however_long_the_ticks_are_held_up() {
    let (shared, mut on_screen) = on_screen_of(&[0.0]);
    let start = shared.time().now();
    for n in 0..SHOWN_NOTED + 100 {
        let moved = Moved {
            off: Some(frame_at(n as f64).picture),
            shown: Some((0.0, 0)),
            queued: Some(0),
        };
        on_screen.note_between_ticks(moved, start);
    }
    assert_eq!(on_screen.shown.len(), SHOWN_NOTED);
    assert!(on_screen.retired.is_some());
    assert_eq!(
        on_screen.gone.len(),
        SHOWN_NOTED + 99,
        "all held till let go of"
    );
    let early = on_screen.let_go_of_gone(start + GONE_FOR / 2);
    assert!(early.is_empty(), "the GPU may draw them still");
    let ticked = on_screen.tick(&shared, &mut Vec::new(), start + GONE_FOR);
    assert_eq!(ticked.gone.len(), SHOWN_NOTED + 99);
    assert_eq!(ticked.shown.len(), SHOWN_NOTED);
    assert!(ticked.retired.is_some() && on_screen.shown.is_empty());
}

#[test]
fn frames_move_on_between_ticks_from_the_tick_playback_starts_in_till_the_one_it_stops_in() {
    let fixture = crate::testing::fixture("clip.mp4");
    let mut player = Player::open(Source::File(fixture), None, stepped(true, false));
    let running = |player: &Player| player.on_screen.read().moves == Moves::On;
    assert!(!running(&player), "still opening");
    ticked_till(&mut player, |player| !player.is_buffering());
    assert_eq!(player.error(), None);
    assert!(
        running(&player),
        "playing from the tick it stopped waiting in"
    );
    player.pause();
    player.tick();
    assert!(!running(&player), "paused");
    player.play();
    player.tick();
    assert!(running(&player));
}

#[test]
fn between_ticks_a_scrub_shows_what_it_has_decoded_from_when_its_asked_and_a_seek_whats_due() {
    let fixture = crate::testing::fixture("clip.mp4");
    let mut player = Player::open(Source::File(fixture), None, stepped(false, false));
    let scrubbing = |player: &Player| player.on_screen.read().scrubbing;
    assert!(!scrubbing(&player));
    player.scrub(Seconds(0.5));
    assert!(scrubbing(&player), "no tick yet");
    player.seek(Seconds(0.5));
    assert!(!scrubbing(&player));
}

#[test]
fn a_player_hands_over_the_frame_taken_off_screen_between_ticks_to_let_go_of_with_its_own() {
    let fixture = crate::testing::fixture("clip.mp4");
    let mut player = Player::open(Source::File(fixture), None, stepped(true, false));
    landed(&mut player);
    assert!(player.on_screen.read().retired.is_none());
    // The next frame comes due, and is put on screen between ticks once
    // it's decoded.
    let time = time_of(&player);
    time.step(FRAME);
    waited_till(&player, |player| {
        (player.shared.frames()).is_some_and(|frames| !frames.is_empty())
    });
    {
        let on_screen = &mut *player.on_screen.write();
        let moved = on_screen.move_on(&player.shared, &mut Vec::new(), None);
        on_screen.note_between_ticks(moved, time.now());
        assert!(on_screen.retired.is_some());
    }
    assert_eq!(frame_number(&player), Some(1));
    assert_eq!(
        player.take_pictures().len(),
        2,
        "the one on screen and the one taken off it"
    );
    assert!(player.take_pictures().is_empty(), "each handed over once");
}

#[test]
fn a_seek_is_on_its_way_till_its_frame_shows_and_a_stall_is_none() {
    let fixture = crate::testing::fixture("clip.mp4");
    let mut player = Player::open(Source::File(fixture), None, stepped(false, false));
    landed(&mut player);
    assert!(!player.is_seeking(), "opened, not sought");
    player.seek(Seconds(1.0));
    assert!(player.is_seeking(), "sought, its frame still to come");
    ticked_till(&mut player, |player| !player.is_seeking());
    assert!(player.frame_pts().is_some_and(|pts| pts > 0.9));

    // A stream played till its server stops, for longer than the test,
    // halfway through: it waits, for no seek.
    let addr = http::serve(stream_media(), Some(Duration::from_secs(60)));
    let source = Source::parse_url(&format!("http://{addr}/stream.ts")).unwrap();
    let mixer = Mixer::patient(48_000);
    let mut player = Player::open(source, Some(mixer.clone()), stepped(true, false));
    // Started on the half it was sent, before its time moves on.
    ticked_till(&mut player, |player| {
        player.has_started() || player.error().is_some()
    });
    let stalled = play_on(&mut player, Some(&mixer), STEP, |player, _| {
        player.is_buffering()
    });
    assert!(stalled, "it runs dry: {:?}", player.error());
    assert!(player.has_started() && !player.is_seeking());
}

/// A sound file's player opened waiting into `mixer`, on `time`, ticked
/// till all its sound is queued, ready to be run into: one short enough
/// for it all to be queued ahead.
fn queued_whole(name: &str, mixer: &Arc<Mixer>, time: &Time) -> Player {
    let fixture = crate::testing::fixture(name);
    let options = PlayerOptions {
        time: time.clone(),
        ..stepped(false, false)
    };
    let mut player = Player::open(Source::File(fixture), Some(mixer.clone()), options);
    ticked_till(&mut player, |player| {
        (player.is_cued() && player.shared.audio_ended()) || player.error().is_some()
    });
    assert_eq!(player.error(), None, "{name}");
    player
}

/// A sound file whose container doesn't say where it starts, sought as it
/// opens, as one that resumes partway is, has the sound from there to its
/// end, as one sought once it's open has.
#[test]
fn a_sound_file_that_resumes_partway_plays_from_there_to_its_end() {
    let name = "western-tags.wav";
    let folder = test_folder("resumed-sound");
    fs::create_dir_all(&folder).unwrap();
    for from in [0.05, 0.1, 0.15] {
        // Each its own, as it's held shut.
        let file = folder.join(format!("{from}.wav"));
        fs::copy(crate::testing::fixture(name), &file).unwrap();
        let time = time_of_its_own();
        let mixer = Mixer::on(48_000, time.clone());
        let options = PlayerOptions {
            time: time.clone(),
            ..stepped(false, false)
        };
        // Its file is held shut till it's sought: nothing of it is read.
        let gate = crate::testing::held_media(file.clone());
        let source = Source::File(file.clone());
        let mut resumed = Player::open(source, Some(mixer.clone()), options);
        resumed.seek(Seconds(from));
        gate.open();
        let mut open = queued_whole(name, &mixer, &time);
        open.seek(Seconds(from));
        for (mut player, when) in [(resumed, "as it opens"), (open, "once it's open")] {
            ticked_till(&mut player, |player| {
                player.shared.audio_ended() || player.error().is_some()
            });
            assert_eq!(player.error(), None, "{name}");
            let audio = player.shared.audio().unwrap();
            let (start, frames) = audio.chunks(|chunks| {
                let frames: usize = chunks.iter().map(|c| c.samples.len() / 2).sum();
                (chunks.front().map(|chunk| chunk.pts), frames)
            });
            let start = start.unwrap_or_else(|| panic!("no sound from {from}, sought {when}"));
            assert!((start - from).abs() < 0.001, "{start} s, sought {when}");
            let end = start + frames as f64 / 48_000.0;
            assert!((end - 0.2).abs() < 0.001, "to {end} s, sought {when}");
        }
    }
}

/// Sought as it opens, a player has none of the sound from the start, even
/// where the decoder has some queued between the seek being numbered and the
/// decoder being told of it.
#[test]
fn a_seek_told_of_once_the_file_has_opened_leaves_no_sound_from_the_start() {
    let source = Source::File(crate::testing::fixture("western-tags.wav"));
    let mixer = Mixer::on(48_000, time_of_its_own());
    let options = PlayerOptions {
        time: mixer.time().clone(),
        ..stepped(false, false)
    };
    let mut player = Player::open(source, Some(mixer), options);
    let serial = player.shared.new_serial();
    let start = |player: &Player| {
        let audio = player.shared.audio()?;
        audio.chunks(|chunks| chunks.front().map(|chunk| chunk.pts))
    };
    waited_till(&player, |player| start(player).is_some());

    let (time, mode) = (0.1, SeekMode::Exact);
    player.send(Command::Seek { time, serial, mode });
    ticked_till(&mut player, |player| {
        player.shared.audio_ended() || player.error().is_some()
    });
    assert_eq!(player.error(), None);
    let start = start(&player).expect("sound from there");
    assert!((start - time).abs() < 0.001, "from {start} s");
}

/// All `player` has queued to be heard, as the mixer adds it in.
fn queued_sound(player: &Player) -> Vec<f32> {
    let audio = player.shared.audio().unwrap();
    audio.chunks(|chunks| {
        (chunks.iter())
            .flat_map(|chunk| chunk.samples[chunk.pos * 2..].to_vec())
            .collect()
    })
}

/// A time that stands still till the test steps it.
fn time_of_its_own() -> Time {
    Time::stepped(Instant::now())
}

/// What `mixer` adds up, a buffer at a time, each as it's heard on
/// `time`, for as long as `frames`.
fn mixed(mixer: &Mixer, time: &Time, frames: usize) -> Vec<f32> {
    let mut heard = Vec::new();
    let mut buffer = vec![0.0f32; 512 * 2];
    while heard.len() < frames * 2 {
        mixer.mix(&mut buffer, 0.0, time.now());
        heard.extend_from_slice(&buffer);
        time.step(Duration::from_secs_f64(512.0 / 48_000.0));
    }
    heard
}

#[test]
fn a_players_bands_move_as_it_plays_and_rest_muted_or_paused() {
    let (mixer, time) = (Mixer::patient(48_000), time_of_its_own());
    let mut player = queued_whole("tune.flac", &mixer, &time);
    let mut spectrum = Spectrum::default();
    assert_eq!(player.bands(&mut spectrum), [0.0; BANDS], "yet to play");
    player.play();
    mixed(&mixer, &time, 4096);
    let bands = player.bands(&mut spectrum);
    assert!(bands.iter().any(|&band| band > 0.2), "{bands:?}");

    player.set_muted(true);
    mixed(&mixer, &time, 512);
    assert_eq!(player.bands(&mut spectrum), [0.0; BANDS], "muted");
    player.set_muted(false);
    mixed(&mixer, &time, 512);
    assert!(player.bands(&mut spectrum).iter().any(|&band| band > 0.2));
    player.pause();
    mixed(&mixer, &time, 512);
    assert_eq!(player.bands(&mut spectrum), [0.0; BANDS], "paused");
}

#[test]
fn a_players_sound_runs_straight_into_the_next_players_with_no_gap() {
    let (mixer, time) = (Mixer::patient(48_000), time_of_its_own());
    let first = queued_whole("tune.flac", &mixer, &time);
    let next = queued_whole("western-tags.wav", &mixer, &time);
    let both = [queued_sound(&first), queued_sound(&next)].concat();
    let mut first = first;
    first.run_into(Some(&next));
    first.play();
    let heard = mixed(&mixer, &time, both.len() / 2 + 2048);
    assert!(
        heard[..both.len()] == both[..],
        "both, straight after each other"
    );
    assert!(
        heard[both.len()..].iter().all(|&s| s == 0.0),
        "and then nothing"
    );
    assert_eq!(next.previous_serial(), Some(first.serial()));

    // Not run into, it waits, unheard.
    let (mixer, time) = (Mixer::patient(48_000), time_of_its_own());
    let mut first = queued_whole("tune.flac", &mixer, &time);
    let next = queued_whole("western-tags.wav", &mixer, &time);
    let sound = queued_sound(&first);
    first.play();
    let heard = mixed(&mixer, &time, sound.len() / 2 + 2048);
    assert!(heard[..sound.len()] == sound[..]);
    assert!(heard[sound.len()..].iter().all(|&s| s == 0.0), "a gap");
    assert_eq!(next.previous_serial(), None);
    // Ready to be run into only once it's done waiting, as it's ticked.
    let fixture = crate::testing::fixture("tune.flac");
    let mut waiting = Player::open(
        Source::File(fixture),
        Some(mixer.clone()),
        stepped(false, false),
    );
    waited_till(&waiting, |waiting| waiting.shared.queued_audio() > 0.0);
    assert!(!waiting.is_cued(), "still waiting");
    waiting.tick();
    assert!(waiting.is_cued());

    // Nor once it was set to run into it and then into nothing.
    let (mixer, time) = (Mixer::patient(48_000), time_of_its_own());
    let mut first = queued_whole("tune.flac", &mixer, &time);
    let next = queued_whole("western-tags.wav", &mixer, &time);
    first.run_into(Some(&next));
    first.run_into(None);
    first.play();
    mixed(&mixer, &time, sound.len() / 2 + 2048);
    assert_eq!(next.previous_serial(), None);
}

/// Play `player`, which `mixer` mixes, on to its end, a `STEP` at a time
/// once it has what's due, nothing but itself waking its decoder: how many
/// frames of its sound are heard, and that it says it's no further on than
/// what there was to hear.
fn heard_to_its_end(player: &mut Player, mixer: &Mixer) -> usize {
    let time = time_of(player);
    let mut buffer = vec![0.0f32; 480 * 2];
    let mut heard = 0;
    while !player.has_played_out() {
        caught_up(player, STEP);
        let until = sound_until(player).unwrap_or(f64::INFINITY);
        assert!(player.position() <= until, "{} s", player.position());
        mixer.mix(&mut buffer, 0.0, time.now());
        heard += heard_in(buffer.as_chunks::<2>().0);
        time.step(STEP);
        player.tick();
    }
    heard
}

/// Where the sound `player` has queued ends.
fn sound_until(player: &Player) -> Option<f64> {
    player.shared.audio()?.chunks(|chunks| {
        let chunk = chunks.back()?;
        Some(chunk.pts + chunk.samples.len() as f64 / 2.0 / f64::from(chunk.rate))
    })
}

/// A decoder that has queued as much as it may sleeps while its player
/// waits, as a sound file opened ahead does. Played, or played on after a
/// pause, it's woken: all of the sound is heard, not only what was queued.
#[test]
fn a_player_that_waited_is_heard_to_its_end_not_only_what_it_had_queued() {
    let mixer = Mixer::patient(48_000);
    let fixture = crate::testing::fixture("tone.m4a");
    let source = Source::File(fixture);
    let mut player = Player::open(source, Some(mixer.clone()), stepped(false, false));
    ticked_till(&mut player, |player| player.is_cued());
    looked_again(&mut player);
    let queued = player.shared.queued_audio();
    assert!(!player.shared.audio_ended(), "{queued} s of its second");
    player.play();
    for _ in 0..10 {
        let time = time_of(&player);
        step_heard(&mut player, &time, &mixer, STEP);
    }
    player.pause();
    looked_again(&mut player);
    let before = player.position();
    player.play();
    let heard = heard_to_its_end(&mut player, &mixer);
    let rest = ((1.0 - before) * 48_000.0) as usize;
    assert!(heard > rest * 98 / 100, "{heard} of {rest} frames");
}

/// As above, run into by the player before it, which only the mixer sees:
/// that wakes its decoder too.
#[test]
fn a_player_run_into_is_heard_to_its_end_not_only_what_it_had_queued() {
    let (mixer, time) = (Mixer::patient(48_000), time_of_its_own());
    let mut first = queued_whole("tune.flac", &mixer, &time);
    let options = PlayerOptions {
        time: time.clone(),
        ..stepped(false, false)
    };
    let fixture = crate::testing::fixture("tone.m4a");
    let mut next = Player::open(Source::File(fixture), Some(mixer.clone()), options);
    ticked_till(&mut next, |player| player.is_cued());
    looked_again(&mut next);
    assert!(!next.shared.audio_ended(), "more of it to come");
    first.run_into(Some(&next));
    first.play();
    mixed(&mixer, &time, 14_400 + 512);
    assert_eq!(next.previous_serial(), Some(first.serial()));
    // All of it's queued, though it isn't told to play yet.
    let mut buffer = vec![0.0f32; 480 * 2];
    let mut heard = 0;
    while !(next.shared.audio_ended() && next.shared.queued_audio() == 0.0) {
        until(|| next.shared.audio_ended() || next.shared.queued_audio() > 0.1);
        mixer.mix(&mut buffer, 0.0, time.now());
        heard += heard_in(buffer.as_chunks::<2>().0);
        time.step(STEP);
    }
    assert!(heard > 46_000, "{heard} of 48,000 frames");
}

/// A file whose disk is too slow to play it on waits where its sound, or
/// its picture, runs out, however long that takes, and says so: where it
/// says it is doesn't run on with nothing to hear or see. Read on, it plays
/// on from there to its end.
#[test]
fn a_file_read_too_slowly_waits_where_it_ran_dry_and_then_plays_on() {
    for (name, seconds) in [("clip.mp4", 2.0), ("clip-one-key.mp4", 6.0)] {
        let mixer = Mixer::patient(48_000);
        let source = Source::File(crate::testing::fixture(name));
        let mut player = Player::open(source, Some(mixer.clone()), stepped(false, false));
        assert_eq!(shown_till_landed(&mut player), [0]);
        assert!(!player.is_stalled());
        let read = Arc::new(Gate::default());
        player.hold_reading(40, Arc::clone(&read));
        player.seek(Seconds(0.0));
        player.play();
        assert!(player.is_buffering() && !player.is_stalled(), "it seeks");
        read.wait_reached(1);
        let time = time_of(&player);
        let mut buffer = vec![0.0f32; 480 * 2];
        // All that was read is decoded before each step.
        let mut until = 0.0f64;
        loop {
            player.decoder_looked_again();
            player.tick();
            if player.is_stalled() {
                break;
            }
            let shown = player.queued().last().map(|pts| pts + 0.5 + 0.04);
            until = until.max(sound_until(&player).or(shown).unwrap_or(0.0));
            assert!(player.position() <= until, "{} s", player.position());
            mixer.mix(&mut buffer, 0.0, time.now());
            time.step(STEP);
        }
        let at = player.position();
        assert!(at > 0.2 && at < seconds - 0.2, "{name}: ran dry at {at}");
        time.step(Duration::from_secs(20));
        player.tick();
        assert_eq!(player.position(), at, "{name}: it waits there");
        assert!(player.is_stalled() && player.is_playing());
        read.open();
        let mut from = None;
        let played_out = play_on(&mut player, Some(&mixer), STEP, |player, _| {
            if !player.is_buffering() {
                from.get_or_insert(player.position());
            }
            player.has_played_out()
        });
        assert!(played_out && !player.is_stalled(), "{name}");
        let from = from.expect("it played on");
        assert!((from - at).abs() < 0.05, "{name}: from {from}, not {at}");
        let end = player.duration().unwrap();
        assert!(end - player.position() < 0.05, "{name}: to its end");
    }
}

/// A file that fails as it plays has nothing more to play: it stays where
/// it failed.
#[test]
fn a_file_that_fails_as_it_plays_stays_where_it_failed() {
    for name in ["clip.mp4", "clip-one-key.mp4"] {
        let mixer = Mixer::patient(48_000);
        let source = Source::File(crate::testing::fixture(name));
        let mut player = Player::open(source, Some(mixer.clone()), stepped(true, false));
        played_steps(&mut player, Some(&mixer), STEP, 20);
        player.fail("read no further".into());
        player.tick();
        let at = player.position();
        assert!(at > 0.1, "{name}: failed at {at}");
        time_of(&player).step(Duration::from_secs(1));
        player.tick();
        assert_eq!(player.position(), at, "{name}");
        assert!(!player.is_stalled(), "it waits for nothing");
    }
}

/// A sound file's own cover, which can take longer to decode than the
/// first of its sound plays, is decoded once its sound is queued, so that
/// starts without a gap.
#[test]
fn a_sound_files_cover_waits_for_its_sound_to_be_queued() {
    let cover = crate::tests::picture_in("cover-after-sound", "art.png", "320x240");
    let tone = tone(48_000);
    let mut args = vec!["-f", "lavfi", "-i", &tone, "-i", cover.to_str().unwrap()];
    args.extend("-map 0 -map 1 -c:a flac -c:v copy -disposition:v attached_pic".split(' '));
    let path = made::media("cover-after-sound/tone.flac", &args);
    let mixer = Mixer::patient(48_000);
    // Played twice as fast, all of its second is decoded ahead.
    let hold = Shared::hold_sound_queued;
    let (mut player, held) = held_where(&path, Some(&mixer), 2.0, hold);
    player.hear();
    let (queued, known) = (player.shared.queued_audio(), player.cover_known());
    held.open();
    assert!(queued > 0.9, "{queued} s queued");
    assert!(!known, "its cover was decoded first");
    assert_eq!(crate::tests::cover_size(&mut player), Some((320, 240)));
}

/// A paused picture decoded again, as it's filtered differently, is the
/// frame on screen; while a seek is on its way, the frame it goes to, or
/// the step waiting for it, the one on screen being from before it.
#[test]
fn a_picture_decoded_again_is_the_one_on_screen_or_the_one_on_its_way() {
    let fixture = crate::testing::fixture("clip.mp4");
    let mut player = Player::open(Source::File(fixture), None, stepped(false, false));
    // Nothing on screen yet: nothing to decode again.
    let serial = player.shared.serial();
    player.refresh();
    assert_eq!(player.shared.serial(), serial, "nothing sought");
    let land = |player: &mut Player| {
        ticked_till(player, |player| {
            player.frame_pts().is_some() && !player.is_seeking()
        });
        let frame = |time: f64| (time * 25.0).round() as i64;
        (frame(player.position()), player.frame_pts().map(frame))
    };
    land(&mut player);

    player.seek(Seconds(0.52));
    assert_eq!(land(&mut player), (13, Some(13)));
    player.refresh();
    assert!(player.is_seeking(), "decoded again");
    assert_eq!(land(&mut player), (13, Some(13)), "where it was");

    // A seek on its way, its frame still to come.
    player.seek(Seconds(1.0));
    player.refresh();
    assert_eq!(land(&mut player), (25, Some(25)), "where it went");

    // A step waiting for one.
    player.seek(Seconds(0.52));
    player.step_to(Seconds(1.2));
    player.refresh();
    assert_eq!(land(&mut player), (30, Some(30)), "where it stepped");
}

/// Tick `player` till the frame at `time`, to the millisecond, is on screen
/// and nothing is on its way.
#[track_caller]
fn shown_at(player: &mut Player, time: f64) {
    ticked_till(player, |player| {
        !player.is_seeking()
            && player
                .frame_pts()
                .is_some_and(|pts| (pts - time).abs() < 0.001)
    });
}

/// A paused picture decoded again stays the same frame, however often, also
/// where the frame before it seems to last until after it starts: in
/// Matroska, which rounds times to a millisecond, and where some frames
/// follow each other sooner than the frame rate says.
#[test]
fn a_picture_decoded_again_stays_its_frame_where_times_are_rounded_or_uneven() {
    let made = |name, picture, how: &str| {
        let mut args = vec!["-f", "lavfi", "-i", picture, "-c:v", "libx264"];
        args.extend(how.split(' '));
        made::media(name, &args)
    };
    let rounded = made(
        "again-rounded.mkv",
        "testsrc2=size=160x120:rate=24000/1001:duration=1",
        "-g 12",
    );
    // Three frames of each six, 60 a second.
    let uneven = made(
        "again-uneven.mkv",
        "testsrc2=size=160x120:rate=60:duration=1,select=lt(mod(n\\,6)\\,3)",
        "-g 12 -fps_mode vfr",
    );
    let of_rounded: Vec<f64> = (0..23).map(|n| f64::from(n) * 1001.0 / 24_000.0).collect();
    let of_uneven = (0..57).filter(|n| n % 6 < 3).map(|n| f64::from(n) / 60.0);
    for (path, times) in [(rounded, of_rounded), (uneven, of_uneven.collect())] {
        let mut player = Player::open(Source::File(path.clone()), None, stepped(false, false));
        for time in times {
            player.step_to(Seconds(time + 0.002));
            shown_at(&mut player, time);
            let frame = |player: &Player| (player.frame_pts(), player.frame_timestamp());
            let shown = frame(&player);
            for again in 1..=2 {
                player.refresh();
                assert!(player.is_seeking(), "decoded again");
                ticked_till(&mut player, |player| !player.is_seeking());
                assert_eq!(frame(&player), shown, "{path:?}, again {again}");
            }
        }
    }
}

/// A picture made of a field stays that field as it's decoded again, the
/// second as the first; no longer deinterlaced, it's the frame of the field.
#[test]
fn a_field_decoded_again_stays_that_field() {
    use filters::{Deblock, Filters};

    if !crate::testing::gpu_draws() {
        return;
    }
    // 25 frames a second, of two fields each, top field first.
    let path = made::media(
        "again-fields.mkv",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=160x120:rate=50:duration=1,tinterlace=interleave_top",
            "-c:v",
            "libx264",
            "-flags",
            "+ildct+ilme",
            "-x264opts",
            "tff=1",
        ],
    );
    let filters = SharedFilters::default();
    let filter = |deinterlace, deblock| {
        filters.set(Filters {
            deinterlace,
            deblock,
            ..Filters::default()
        });
    };
    filter(true, Deblock::Off);
    let options = PlayerOptions {
        filters: filters.clone(),
        ..stepped(false, false)
    };
    let mut player = Player::open(Source::File(path), None, options);
    for (time, second) in [(0.0, false), (0.02, true), (0.40, false), (0.42, true)] {
        player.step_to(Seconds(time + 0.002));
        shown_at(&mut player, time);
        assert_eq!(player.shows_second_field(), second, "at {time}");
        for deblock in [Deblock::Light, Deblock::Off] {
            filter(true, deblock);
            player.refresh();
            ticked_till(&mut player, |player| !player.is_seeking());
            let shown = (player.frame_pts().unwrap(), player.shows_second_field());
            assert!((shown.0 - time).abs() < 0.001, "{} at {time}", shown.0);
            assert_eq!(shown.1, second, "at {time}");
        }
    }
    filter(false, Deblock::Off);
    player.refresh();
    shown_at(&mut player, 0.40);
    assert!(!player.shows_second_field(), "the frame whole");
}

/// Paused, the frame on screen is read as the colors picked once it's decoded
/// again, and as its label says once none are.
#[test]
fn a_paused_picture_decoded_again_is_read_as_the_colors_picked() {
    use crate::hdr::ColorFormat;

    let options = stepped(false, false);
    let tone = options.tone.clone();
    let path = crate::testing::fixture("clip.mp4");
    let mut player = Player::open(Source::File(path), None, options);
    player.step_to(Seconds(0.402));
    shown_at(&mut player, 0.40);
    assert_eq!(player.offered(), Offered::Sdr);
    for (colors, offered) in [
        (Some(ColorFormat::Hdr10), Offered::Hdr),
        (Some(ColorFormat::Sdr), Offered::Sdr),
        (Some(ColorFormat::Hlg), Offered::Hdr),
        (None, Offered::Sdr),
    ] {
        tone.set_colors(colors);
        player.refresh();
        // Told before its frame is queued, it's taken in at a tick after.
        ticked_till(&mut player, |player| {
            !player.is_seeking() && player.offered() == offered
        });
        assert!((player.frame_pts().unwrap() - 0.40).abs() < 0.001);
    }
}

/// Two files played with one tone, as a block's are, the next opened while
/// the one before is on screen, as for a cast: each player goes by the kind
/// of its own pictures, whichever were converted last.
#[test]
fn players_that_share_a_tone_each_know_the_kind_of_their_own_pictures() {
    let tone = SharedTone::default();
    let open = |name| {
        let options = PlayerOptions {
            tone: tone.clone(),
            ..stepped(false, false)
        };
        Player::open(Source::File(crate::testing::fixture(name)), None, options)
    };
    let shown = |player: &mut Player, offered| {
        assert_eq!(player.offered(), Offered::Sdr, "before its first picture");
        ticked_till(player, |player| {
            player.frame().is_some() && player.offered() == offered
        });
    };
    let mut hdr = open("clip-hdr10.mkv");
    shown(&mut hdr, Offered::Hdr);
    let mut sdr = open("clip.mp4");
    shown(&mut sdr, Offered::Sdr);
    hdr.tick();
    assert_eq!(hdr.offered(), Offered::Hdr, "the next one's pictures told");
    let mut next = open("clip-hdr10.mkv");
    shown(&mut next, Offered::Hdr);
    sdr.tick();
    assert_eq!(sdr.offered(), Offered::Sdr, "the next one's pictures told");
}

/// Wait till a frame of its last seek is decoded, without ticking.
fn decoded_since_seek(player: &Player) {
    let serial = player.shared.serial();
    waited_till(player, |player| {
        (player.shared.frames()).is_some_and(|frames| frames.iter().any(|f| f.serial == serial))
    });
}

/// The number of the frame on screen of a 25 a second file.
fn frame_number(player: &Player) -> Option<i64> {
    player.frame_pts().map(|pts| (pts * 25.0).round() as i64)
}

/// The frames `player` shows, by number at 25 a second, each once, from
/// the one on screen now, as it's ticked till it has what it waits for and
/// no step is on its way.
#[track_caller]
fn shown_till_landed(player: &mut Player) -> Vec<i64> {
    let mut shown = Vec::from_iter(frame_number(player));
    ticked_till(player, |player| {
        if let Some(frame) = frame_number(player)
            && shown.last() != Some(&frame)
        {
            shown.push(frame);
        }
        let landed = frame_number(player).is_some()
            && !player.is_buffering()
            && player.seeking_to().is_none();
        landed || player.error().is_some()
    });
    assert_eq!(player.error(), None, "at {shown:?}");
    shown
}

#[test]
fn a_step_waits_for_the_seek_on_its_way_to_show_its_frame() {
    let fixture = crate::testing::fixture("clip.mp4");
    let mut player = Player::open(Source::File(fixture), None, stepped(false, false));
    assert_eq!(shown_till_landed(&mut player), [0]);
    assert_eq!(player.seeking_to(), None);
    let near = |to: Option<f64>, time: f64| to.is_some_and(|to| (to - time).abs() < 1e-6);

    player.step_to(Seconds(0.62));
    assert!(near(player.seeking_to(), 0.62), "it goes on at once");
    assert_eq!(shown_till_landed(&mut player), [0, 15]);

    // The step's frame is kept, decoded ahead of the one shown, and the
    // seek's isn't, further on than the 16 frames decoded ahead.
    let kept = |player: &Player, time: f64| player.frame_cache().has(player.made(), time);
    waited_till(&player, |player| kept(player, 0.82));
    assert!(!kept(&player, 1.62));
    player.seek(Seconds(1.62));
    player.step_to(Seconds(0.82));
    assert!(near(player.seeking_to(), 0.82), "its seek's on its way");
    // That one's frame shows first, for a tick at least.
    decoded_since_seek(&player);
    assert!(player.tick().animate, "its step's still to go");
    assert_eq!(frame_number(&player), Some(40), "that one's frame first");
    assert_eq!(shown_till_landed(&mut player), [40, 20]);
    assert_eq!(player.seeking_to(), None);

    // A seek in the meantime lets go of it; neither seek's frame kept.
    player.frame_cache().close();
    player.seek(Seconds(1.54));
    player.step_to(Seconds(0.42));
    player.frame_cache().close();
    player.seek(Seconds(1.42));
    assert!(near(player.seeking_to(), 1.42));
    assert_eq!(shown_till_landed(&mut player), [20, 35]);
}

#[test]
fn a_live_stream_sent_live_lets_go_of_a_step_waiting_for_a_seek() {
    let (_folder, mut player) = playing_live("live-step", 0, 3);
    let opened = player.frame_pts().unwrap();
    player.seek(Seconds(-0.5));
    player.step_to(Seconds(-0.46));
    player.go_live();
    let live = landed(&mut player);
    assert!((live - opened).abs() < 0.1, "where it opened, not {live}");
    assert_eq!(player.seeking_to(), None);
}

#[test]
fn files_added_to_a_stream_play_on_its_timeline() {
    let addr = http::serve(stream_media(), None);
    let source = Source::parse_url(&format!("http://{addr}/hls/vod.m3u8")).unwrap();
    let mixer = Mixer::patient(48_000);
    let mut player = Player::open(source, Some(mixer.clone()), stepped(false, false));
    landed(&mut player);

    let folder = test_folder("added-to-a-stream");
    fs::create_dir_all(&folder).unwrap();
    let other = folder.join("other.srt");
    fs::copy(crate::testing::fixture("clip.srt"), &other).unwrap();
    let tracks = crate::added::tracks(&other, TrackKind::Subtitle, None).unwrap();
    let subtitles = player.add_tracks(tracks, TrackKind::Subtitle).unwrap();
    player.select_track(TrackKind::Subtitle, Some(subtitles));
    assert_eq!(subtitles_at(&mut player, 0.5, &["First"]), ["First"]);
    assert_eq!(subtitles_at(&mut player, 1.5, &["Second"]), ["Second"]);

    let tone = crate::testing::fixture("tone.m4a");
    let tracks = crate::added::tracks(&tone, TrackKind::Audio, None).unwrap();
    let sound = player.add_tracks(tracks, TrackKind::Audio).unwrap();
    player.select_track(TrackKind::Audio, Some(sound));
    let heard_from = |player: &mut Player, time: f64| {
        player.seek(Seconds(time));
        let landed = landed(player);
        assert!(
            (landed - time).abs() < 0.045,
            "seek to {time} landed on {landed}"
        );
        player.play();
        let heard = heard_in(&played_steps(player, Some(&mixer), STEP, 40));
        player.pause();
        heard
    };
    assert!(
        heard_from(&mut player, 0.2) >= 4800,
        "its start, the stream's"
    );
    assert_eq!(heard_from(&mut player, 2.5), 0, "past its end");
    assert_eq!(player.info().unwrap().audio_track, Some(sound));
}

/// What subtitles `player` shows at `time`, sought to, once those are
/// `expected`.
fn subtitles_at(player: &mut Player, time: f64, expected: &[&str]) -> Vec<String> {
    player.seek(Seconds(time));
    let landed = landed(player);
    assert!(
        (landed - time).abs() < 0.045,
        "seek to {time} landed on {landed}"
    );
    ticked_till(player, |player| subtitle_text(player) == expected);
    subtitle_text(player)
}

/// Options prefetching frames around the playhead while it's paused.
pub(super) fn prefetching() -> PlayerOptions {
    PlayerOptions {
        prefetch: true,
        ..stepped(false, false)
    }
}

/// Whether its prefetching decodes now.
fn prefetches(player: &Player) -> bool {
    player.kept.prefetch.as_ref().is_some_and(Prefetch::is_busy)
}

/// The playhead its prefetching last decoded around, once it's done
/// something there: it stays, where it may decode and stop before it's
/// looked at.
fn decoded_around(player: &Player) -> Option<Around> {
    player
        .kept
        .prefetch
        .as_ref()
        .and_then(Prefetch::decoded_around)
}

/// Tick it till its prefetching has kept every frame from `from` to `to`,
/// and knows the keyframe after each before `to`, where a skip lands.
fn prefetched(player: &mut Player, from: f64, to: f64) {
    ticked_till(player, |player| {
        let (cache, made) = (player.frame_cache().clone(), player.made());
        let keyframes = cache.keyframes();
        let known = (keyframes.iter())
            .filter(|&&(key, _)| key < to)
            .all(|&(_, next)| next.is_some());
        cache.gaps(made, from, to).is_empty() && !keyframes.is_empty() && known
    });
}

/// What `picture` shows, pixel by pixel.
fn pixels(picture: Option<Picture>) -> Vec<[u16; 3]> {
    still::shown(
        &picture.expect("a picture"),
        crate::picture::Look::default(),
        false,
    )
    .unwrap()
    .pixels
}

#[test]
fn a_seek_onto_a_frame_kept_shows_it_at_once_as_an_exact_seek_does() {
    let fixture = crate::testing::fixture("clip.mp4");
    let mut player = Player::open(Source::File(fixture.clone()), None, stepped(false, false));
    let mut sought = Player::open(Source::File(fixture), None, stepped(false, false));
    assert_eq!(shown_till_landed(&mut player), [0]);
    assert_eq!(shown_till_landed(&mut sought), [0]);
    // Stepped on a frame at a time, each kept.
    for frame in 1..=13 {
        step_to_frame(&mut player, frame);
        assert_eq!(shown_till_landed(&mut player), [frame - 1, frame]);
    }

    for (time, frame) in [(0.2, 5), (0.5, 12), (0.0, 0), (0.53, 13), (0.3, 7)] {
        let serial = player.shared.serial();
        player.seek(Seconds(time));
        assert!(!player.is_seeking(), "at {time}, kept");
        assert_eq!(frame_number(&player), Some(frame));
        assert_eq!(player.position(), time);
        assert!(player.shared.serial() > serial, "earlier frames let go of");
        // The picture an exact seek decodes there.
        sought.seek(Seconds(time));
        shown_till_landed(&mut sought);
        assert_eq!(frame_number(&sought), Some(frame));
        assert!(
            pixels(player.frame()) == pixels(sought.frame()),
            "at {time}"
        );
        // Kept on screen as the decoder gets there.
        let shown = player.frame().unwrap().id();
        assert_eq!(*shown_till_landed(&mut player).last().unwrap(), frame);
        assert_eq!(player.frame().unwrap().id(), shown, "at {time}");
    }

    // On from there, as from any seek.
    step_to_frame(&mut player, 9);
    assert_eq!(shown_till_landed(&mut player), [7, 9]);
    player.play();
    let played_on = play_on(&mut player, None, FRAME, |player, _| {
        frame_number(player) > Some(9)
    });
    assert!(played_on, "{:?}", player.error());
    assert_eq!(frame_number(&player), Some(10), "the frame after");
}

#[test]
fn a_seek_onto_a_frame_not_kept_decodes_it() {
    let options = stepped(false, false);
    let (tone, filters) = (options.tone.clone(), options.filters.clone());
    let fixture = crate::testing::fixture("clip.mp4");
    let mut player = Player::open(Source::File(fixture), None, options);
    assert_eq!(shown_till_landed(&mut player), [0]);
    for frame in 1..=13 {
        step_to_frame(&mut player, frame);
        shown_till_landed(&mut player);
    }
    let at_once = |player: &mut Player, time: f64| {
        player.seek(Seconds(time));
        let at_once = !player.is_seeking();
        shown_till_landed(player);
        at_once
    };
    assert!(at_once(&mut player, 0.2), "kept");
    // Not decoded yet: past the 16 frames decoded ahead of those stepped
    // to. Then decoded from the keyframe at 1 s, but passed over on the
    // way to the seek's frame, not made to be shown.
    assert!(!at_once(&mut player, 1.5), "ahead");
    assert!(!at_once(&mut player, 1.38), "on the way to one");

    // Converted otherwise: those kept look as they did.
    tone.set(crate::picture::Tone::all().nth(1).unwrap());
    player.seek(Seconds(0.2));
    assert!(player.is_seeking(), "tone mapped otherwise");
    // Its own frame's kept as it's decoded, made as they're made now,
    // before it ticks.
    decoded_since_seek(&player);
    assert!(player.frame_cache().has(player.made(), 0.2), "its own kept");
    shown_till_landed(&mut player);
    // Those decoded since are kept.
    ticked_till(&mut player, |player| {
        player.frame_cache().has(player.made(), 0.28)
    });
    assert!(at_once(&mut player, 0.28), "decoded since");

    // Filtered: none kept.
    let mut filtered = filters.get();
    filtered.deinterlace = true;
    filters.set(filtered);
    player.tick();
    assert!(!at_once(&mut player, 0.24), "filtered");
    assert!(!at_once(&mut player, 0.28), "filtered since");
    filters.set(filters::Filters::default());

    // Another video track, or the same again: none of those before.
    player.seek(Seconds(0.4));
    shown_till_landed(&mut player);
    // On to the frame decoded after it, once kept: picked again there,
    // past the one at 0.4.
    let kept = |player: &Player| player.frame_cache().has(player.made(), 0.45);
    waited_till(&player, kept);
    assert!(at_once(&mut player, 0.45), "kept");
    player.select_track(TrackKind::Video, None);
    player.select_track(TrackKind::Video, Some(0));
    shown_till_landed(&mut player);
    assert!(!at_once(&mut player, 0.4), "kept of another pick");

    // Nor once it plays.
    player.seek(Seconds(1.0));
    shown_till_landed(&mut player);
    player.play();
    assert!(player.frame_cache().is_empty(), "let go of as it plays");
    // Five frames decoded and shown as it plays.
    played_steps(&mut player, None, FRAME, 5);
    assert_eq!(frame_number(&player), Some(30));
    assert!(player.frame_cache().is_empty(), "none kept while it plays");
    player.pause();
    assert!(!at_once(&mut player, 1.04), "nothing kept then");
}

#[test]
fn a_skip_onto_a_frame_kept_lands_where_the_demuxer_does_at_once() {
    // One keyframe, at the start of 6 seconds.
    let fixture = crate::testing::fixture("clip-one-key.mp4");
    let mut player = Player::open(Source::File(fixture), None, prefetching());
    shown_till_landed(&mut player);
    player.seek(Seconds(3.0));
    shown_till_landed(&mut player);
    prefetched(&mut player, 0.0, 6.0);

    // Far past the keyframe, back: onto it. Near it, onto the frame
    // asked for. Forward, with no keyframe after it: the frame asked for.
    for (from, by, landed, frame) in [
        (3.0, -1.0, 0.0, 0),
        (1.5, -0.6, 0.9, 22),
        (3.0, 1.0, 4.0, 100),
    ] {
        player.seek(Seconds(from));
        shown_till_landed(&mut player);
        player.seek_by(Seconds(by));
        assert!(!player.is_seeking(), "{by} from {from}, kept");
        assert!(
            (player.position() - landed).abs() < 1e-9,
            "{by} from {from}"
        );
        assert_eq!(frame_number(&player), Some(frame));
        assert_eq!(*shown_till_landed(&mut player).last().unwrap(), frame);
    }
}

#[test]
fn prefetching_fills_around_the_playhead_while_paused_and_gives_way_at_once() {
    let fixture = crate::testing::fixture("clip-one-key.mp4");
    let mut player = Player::open(Source::File(fixture), None, prefetching());
    shown_till_landed(&mut player);
    player.seek(Seconds(0.4));
    shown_till_landed(&mut player);
    ticked_till(&mut player, |player| {
        decoded_around(player).is_some_and(|around| around.time == 0.4)
    });
    let wanted = player
        .kept
        .prefetch
        .as_ref()
        .and_then(Prefetch::wanted)
        .unwrap();
    assert_eq!((wanted.time, wanted.stream), (0.4, 0));

    // A seek to a frame it doesn't reach, 5 s past the playhead and no
    // keyframe, however much it's kept meanwhile.
    let cache = player.frame_cache().clone();
    let far = 5.7;
    assert!(!cache.has(player.made(), far));
    player.seek(Seconds(far));
    assert!(player.is_seeking());
    assert_eq!(
        player.kept.prefetch.as_ref().unwrap().wanted(),
        None,
        "at once"
    );
    // Nor at a tick before it lands, decoding on to it from 0 s.
    player.tick();
    assert!(player.is_seeking());
    let prefetch = player.kept.prefetch.as_ref().unwrap();
    assert_eq!(prefetch.wanted(), None, "nor as it ticks");
    waited_till(&player, |player| !prefetches(player));
    // Landed, around there.
    shown_till_landed(&mut player);
    player.tick();
    let wanted = player
        .kept
        .prefetch
        .as_ref()
        .and_then(Prefetch::wanted)
        .unwrap();
    assert_eq!(wanted.time, far);

    // Playing: none, nor kept.
    player.play();
    assert_eq!(player.kept.prefetch.as_ref().unwrap().wanted(), None);
    waited_till(&player, |player| !prefetches(player));
    assert!(cache.is_empty());
}

#[test]
fn a_seek_onto_the_frame_shown_leaves_it_drawn_and_one_onto_another_retires_it() {
    let fixture = crate::testing::fixture("clip.mp4");
    let mut player = Player::open(Source::File(fixture), None, stepped(false, false));
    shown_till_landed(&mut player);
    let kept = |player: &Player, time: f64| player.frame_cache().has(player.made(), time);
    waited_till(&player, |player| kept(player, 0.01) && kept(player, 0.2));
    assert!(player.tick().retired.is_none());
    let first = player.frame().unwrap().id();

    // Into the frame shown: the same picture, kept as it was decoded.
    player.seek(Seconds(0.01));
    assert!(!player.is_seeking());
    assert_eq!(player.frame().unwrap().id(), first);
    let retired = player.tick().retired.map(|picture| picture.id());
    assert_ne!(retired, Some(first), "still drawn");

    player.seek(Seconds(0.2));
    assert!(!player.is_seeking());
    let retired = player.tick().retired.map(|picture| picture.id());
    assert_eq!(retired, Some(first));
}

#[test]
fn frames_kept_are_let_go_of_with_the_player() {
    let fixture = crate::testing::fixture("clip-one-key.mp4");
    let mut player = Player::open(Source::File(fixture), None, prefetching());
    shown_till_landed(&mut player);
    ticked_till(&mut player, |player| decoded_around(player).is_some());
    let cache = Arc::downgrade(player.frame_cache());
    assert!(!cache.upgrade().unwrap().is_empty());
    drop(player);
    // Once each of its threads has let go of them: the cache going is a
    // change.
    crate::testing::until(|| cache.strong_count() == 0);
}

#[test]
fn a_stream_is_not_prefetched() {
    let folder = test_folder("a_stream_is_not_prefetched");
    fs::create_dir_all(&folder).unwrap();
    fs::copy(crate::testing::fixture("clip.mp4"), folder.join("clip.mp4")).unwrap();
    let addr = http::serve(folder, None);
    let source = Source::parse_url(&format!("http://{addr}/clip.mp4")).unwrap();
    let mut player = Player::open(source, None, prefetching());
    landed(&mut player);
    // A tick with what it plays known starts prefetching, if it would.
    player.tick();
    assert!(player.info().is_some() && player.shared.start_offset().is_some());
    assert!(player.kept.prefetch.is_none());
}

#[test]
fn frames_kept_are_its_own_at_its_resolution_limit() {
    // A file opened again at another limit, as a new limit has it.
    let fixture = crate::testing::fixture("clip.mp4");
    let mut whole = Player::open(Source::File(fixture.clone()), None, stepped(false, false));
    assert_eq!(shown_till_landed(&mut whole), [0]);
    whole.seek(Seconds(1.5));
    shown_till_landed(&mut whole);
    // Into the frame it landed on, kept as it was decoded.
    whole.seek(Seconds(1.51));
    assert!(!whole.is_seeking(), "kept");
    assert_eq!(whole.frame().unwrap().size(), (160, 120));

    let limited = PlayerOptions {
        max_short_side: Some(60),
        ..stepped(false, false)
    };
    let mut player = Player::open(Source::File(fixture), None, limited);
    assert_eq!(shown_till_landed(&mut player), [0]);
    player.seek(Seconds(1.54));
    assert!(player.is_seeking(), "none of the other's");
    shown_till_landed(&mut player);
    assert_eq!(player.frame().unwrap().size(), (80, 60));
    player.seek(Seconds(0.0));
    assert!(!player.is_seeking(), "its own, kept");
    assert_eq!(player.frame().unwrap().size(), (80, 60));
}

/// What the previews of `player` show at `time` once it's settled.
#[track_caller]
fn previewed(player: &mut Player, time: f64) -> Previewed {
    let mut last = Previewed::Coming;
    until(|| {
        last = player.preview_at(time);
        matches!(last, Previewed::Exact(_) | Previewed::Nothing)
    });
    last
}

#[test]
fn playing_it_keeps_its_frames_beside_another_player_of_its_file_telling_the_cache_its_speed() {
    let clip = Source::File(crate::testing::fixture("clip.mp4"));
    let mut one = Player::open(clip.clone(), None, stepped(false, false));
    let (cache, taker) = (joined(&mut one), one.joined.taker);
    assert_eq!(cache.taker(taker), Some(None), "paused");
    one.play();
    assert_eq!(cache.taker(taker), None, "playing alone");
    let mut two = Player::open(clip, None, stepped(false, false));
    assert!(Arc::ptr_eq(&joined(&mut two), &cache));
    one.keep_frames();
    assert_eq!(cache.taker(taker), Some(Some(1.0)), "beside another");
    one.set_speed(2.0);
    one.keep_frames();
    assert_eq!(cache.taker(taker), Some(Some(2.0)));
    one.pause();
    assert_eq!(cache.taker(taker), Some(None));
    one.play();
    drop(two);
    one.keep_frames();
    assert_eq!(cache.taker(taker), None, "alone again");
}

/// The cache of `player`'s file, joined once its decode thread says which
/// file it is: told how it plays.
fn joined(player: &mut Player) -> Arc<FrameCache> {
    until(|| {
        player.hear();
        player.has_frames_to_share()
    });
    player.keep_frames();
    frame_cache::hooks::share(player);
    player.frame_cache().clone()
}

/// What tells a file apart, to share its frame cache, is read on its
/// decode thread, not where it's opened: while its disk doesn't answer,
/// its players are opened, and each keeps its frames by itself. Once it
/// answers, they join one cache, which takes the frames of the paused one,
/// and not those of the one playing.
#[test]
fn a_file_is_told_apart_on_its_decode_thread_not_where_it_opens() {
    let clip = crate::testing::fixture("clip.mp4");
    let path = made::in_own_folder(&clip, "told-apart", &[] as &[(&str, &[u8])]);
    let held = frame_cache::hooks::hold(&path);
    let clip = Source::File(path);
    let mut paused = Player::open(clip.clone(), None, stepped(false, false));
    let mut playing = Player::open(clip, None, stepped(true, false));
    assert!(!held.read_where_held(), "read where it was opened");
    held.gate.wait_reached(2);
    for player in [&mut paused, &mut playing] {
        player.hear();
        assert!(!player.has_frames_to_share(), "not told apart yet");
        frame_cache::hooks::share(player);
        assert_eq!(player.frame_cache().players(), 1, "by itself");
    }
    assert_eq!(frame_cache::hooks::with_files(|files| files.len()), 0);
    held.gate.open();
    let cache = joined(&mut paused);
    assert!(Arc::ptr_eq(&joined(&mut playing), &cache), "one cache");
    assert_eq!(cache.players(), 2);
    assert_eq!(cache.taker(paused.joined.taker), Some(None), "paused");
    assert_eq!(
        cache.taker(playing.joined.taker),
        Some(Some(1.0)),
        "beside it"
    );
}

/// A player closed before its disk says which file it is joins nothing, and
/// what its decode thread says later finds nobody.
#[test]
fn a_player_closed_before_its_file_is_told_apart_joins_nothing() {
    let clip = crate::testing::fixture("clip.mp4");
    let path = made::in_own_folder(&clip, "closed-early", &[] as &[(&str, &[u8])]);
    let held = frame_cache::hooks::hold(&path);
    let player = Player::open(Source::File(path), None, stepped(false, false));
    held.gate.wait_reached(1);
    let cache = Arc::downgrade(player.frame_cache());
    drop(player);
    held.gate.open();
    // Its decode thread ends, and lets go of the cache it had for itself.
    until(|| cache.strong_count() == 0);
    let (files, unbalanced) =
        frame_cache::hooks::with_files(|files| (files.len(), files.needs_balance()));
    assert_eq!((files, unbalanced), (0, false));
}

/// The frames a paused player decoded before it joined the cache another
/// player of its file made are found there: a seek onto one shows it at once,
/// for the other player as well.
#[test]
fn frames_decoded_before_a_player_joined_its_file_are_in_its_cache() {
    let clip = Source::File(crate::testing::fixture("clip.mp4"));
    let mut first = Player::open(clip.clone(), None, stepped(false, false));
    shown_till_landed(&mut first);
    let cache = joined(&mut first);
    let mut second = Player::open(clip, None, stepped(false, false));
    shown_till_landed(&mut second);
    second.seek(Seconds(1.5));
    shown_till_landed(&mut second);
    assert!(!Arc::ptr_eq(second.frame_cache(), &cache), "by itself yet");
    let made = second.made();
    assert!(second.frame_cache().has(made, 1.5) && !cache.has(made, 1.5));

    let before = Arc::downgrade(second.frame_cache());
    assert!(Arc::ptr_eq(&joined(&mut second), &cache));
    until(|| cache.has(made, 1.5));
    until(|| before.strong_count() == 0);
    assert_eq!(cache.usage().1, 2 * frame_cache::CACHE_BYTES);
    for player in [&mut first, &mut second] {
        player.seek(Seconds(1.51));
        assert!(!player.is_seeking(), "kept");
    }
    // As are those decoded from then on.
    assert!(!cache.has(made, 1.0));
    second.seek(Seconds(1.0));
    shown_till_landed(&mut second);
    assert!(cache.has(made, 1.0), "decoded since");
    drop(second);
    let balanced = frame_cache::hooks::with_files(|files| {
        assert!(files.needs_balance(), "one left");
        drop(files.balance());
        files.needs_balance()
    });
    assert!(!balanced);
    assert_eq!(cache.usage().1, frame_cache::CACHE_BYTES, "shrunk back");
}

/// The frames around a paused player are decoded into the cache it joined, the
/// ones it had filled before moved there.
#[test]
fn a_player_that_joined_its_file_goes_on_filling_that_cache() {
    let clip = Source::File(crate::testing::fixture("clip-one-key.mp4"));
    let mut first = Player::open(clip.clone(), None, stepped(false, false));
    shown_till_landed(&mut first);
    let cache = joined(&mut first);
    let mut second = Player::open(clip, None, prefetching());
    shown_till_landed(&mut second);
    ticked_till(&mut second, |player| decoded_around(player).is_some());
    assert!(Arc::ptr_eq(&joined(&mut second), &cache));
    second.seek(Seconds(3.0));
    shown_till_landed(&mut second);
    prefetched(&mut second, 0.0, 6.0);
}

/// A player that leaves wakes the app's windows, for one to divide the memory
/// again.
#[test]
fn a_player_that_goes_wakes_the_windows() {
    let clip = Source::File(crate::testing::fixture("clip.mp4"));
    let options = stepped(false, false);
    let nudge = options.nudge.clone();
    let player = Player::open(clip, None, options);
    let nudged = nudge.listen();
    drop(player);
    assert!(nudged.now_or_never().is_some());
}

#[test]
fn its_previews_look_first_in_the_cache_of_its_file() {
    let clip = Source::File(crate::testing::fixture("clip.mp4"));
    let mut first = Player::open(clip.clone(), None, stepped(false, false));
    shown_till_landed(&mut first);
    let cache = joined(&mut first);
    first.seek(Seconds(1.5));
    shown_till_landed(&mut first);
    // Previewing already as it joins, or from then on.
    for previewing in [true, false] {
        let mut second = Player::open(clip.clone(), None, stepped(false, false));
        shown_till_landed(&mut second);
        if previewing {
            assert!(matches!(previewed(&mut second, 1.0), Previewed::Exact(_)));
        }
        let watched = second.preview_thread().expect("its previews");
        let found = watched.cached();
        assert!(Arc::ptr_eq(&joined(&mut second), &cache));
        assert!(matches!(previewed(&mut second, 1.5), Previewed::Exact(_)));
        assert_eq!(watched.cached(), found + 1, "previewing: {previewing}");
    }
}

#[test]
fn a_preview_is_the_frame_an_exact_seek_shows() {
    for hardware in [false, true] {
        let options = PlayerOptions {
            hardware_decoding: hardware,
            ..stepped(false, false)
        };
        let fixture = crate::testing::fixture("clip.mp4");
        let mut player = Player::open(Source::File(fixture), None, options);
        shown_till_landed(&mut player);
        assert!(player.has_previews(), "a file with video");
        for time in [0.5, 1.5, 1.97, 0.0, 1.02] {
            player.seek(Seconds(time));
            shown_till_landed(&mut player);
            let Previewed::Exact(preview) = previewed(&mut player, time) else {
                panic!("no picture at {time}, hardware {hardware}");
            };
            let shown = player.frame_pts().unwrap();
            assert!(
                (preview.time - shown).abs() < 1e-6,
                "{} at {time}",
                preview.time
            );
            let seen = still::shown(
                &player.frame().unwrap(),
                crate::picture::Look::default(),
                false,
            )
            .unwrap();
            let image = &preview.image;
            let (width, height) = (image.size(0).width.0, image.size(0).height.0);
            assert_eq!((width as u32, height as u32), (seen.width, seen.height));
            // Its pixels the same, but for rounding.
            let bgra = image.as_bytes(0).unwrap();
            let most = (bgra.as_chunks::<4>().0.iter().zip(&seen.pixels))
                .flat_map(|(bgra, &[r, g, b])| {
                    [(bgra[2], r), (bgra[1], g), (bgra[0], b)]
                        .map(|(made, seen)| (i32::from(made) - i32::from(seen / 257)).abs())
                })
                .max()
                .unwrap();
            assert!(most <= 1, "off by {most} at {time}, hardware {hardware}");
        }
    }
}

#[test]
fn a_file_of_sound_alone_and_a_stream_have_no_previews() {
    let known = |player: &mut Player| {
        ticked_till(player, |player| {
            player.is_known() || player.error().is_some()
        });
        player.is_known()
    };
    let fixture = crate::testing::fixture("tone.m4a");
    let mixer = Some(Mixer::detached(48_000));
    let mut sound = Player::open(Source::File(fixture), mixer, stepped(false, false));
    assert!(known(&mut sound), "{:?}", sound.error());
    assert!(!sound.has_previews());
    assert!(matches!(sound.preview_at(0.5), Previewed::Nothing));
    // A stream of video, as it isn't read twice.
    let path = crate::testing::fixture("clip.mp4");
    let addr = http::serve(path.parent().unwrap().to_path_buf(), None);
    let source = Source::parse_url(&format!("http://{addr}/clip.mp4")).unwrap();
    let mut stream = Player::open(source, None, stepped(false, false));
    assert!(known(&mut stream) && stream.has_video());
    assert!(!stream.has_previews());
    assert!(matches!(stream.preview_at(0.5), Previewed::Nothing));
    // A file of video has them.
    let fixture = crate::testing::fixture("clip.mp4");
    let mut file = Player::open(Source::File(fixture), None, stepped(false, false));
    assert!(known(&mut file) && file.has_previews());
}

#[test]
fn a_file_known_has_where_it_starts_known_and_so_its_previews() {
    // A copy of its own, its decode thread held once it knows the file,
    // before it reads a packet.
    let folder = test_folder("known-start");
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("clip.mp4");
    fs::copy(crate::testing::fixture("clip.mp4"), &path).unwrap();
    let gate = Arc::new(crate::testing::Gate::default());
    (crate::decoder::HELD_KNOWN.lock().unwrap()).push((path.clone(), gate.clone()));
    let mut player = Player::open(Source::File(path), None, stepped(false, false));
    gate.wait_reached(1);
    player.hear();
    assert!(player.is_known());
    assert!(player.shared.start_offset().is_some());
    assert!(player.has_previews());
    gate.open();
}

/// Whether a file has a cover, found or not, is known only once what the
/// file holds is: whoever finds its cover known can show it as what it is.
#[test]
fn a_file_is_known_before_its_cover_is_looked_for() {
    let picture = crate::testing::root().join("resources/macos/dmg-background.tiff");
    let beside = [("cover.tiff", fs::read(picture).unwrap())];
    // Sound with a picture beside it, sound with none, and video, which
    // has none to look for.
    for (test, name, files) in [
        ("known-covered", "tone.m4a", &beside[..]),
        ("known-coverless", "tone.m4a", &[]),
        ("known-video", "clip.mp4", &[]),
    ] {
        let path = made::in_own_folder(&crate::testing::fixture(name), test, files);
        let gate = Arc::new(Gate::default());
        (crate::decoder::HELD_KNOWN.lock().unwrap()).push((path.clone(), gate.clone()));
        let mixer = Mixer::detached(48_000);
        let mut player = Player::open(Source::File(path), Some(mixer), stepped(false, false));
        gate.wait_reached(1);
        player.hear();
        let known = player.is_known();
        let looked = (player.shared.covers_looked_for(), player.cover_known());
        gate.open();
        assert!(known, "{test}");
        assert_eq!(looked, (0, false), "{test}: as the file is known");
        crate::testing::until(|| {
            player.hear();
            player.cover_known()
        });
        assert_eq!(player.cover().is_some(), !files.is_empty(), "{test}");
    }
}

/// Without a test's hooks, a player's previews look in its frame cache
/// first. A test's look there as its thread's switch says.
#[test]
fn without_a_tests_hooks_previews_look_in_the_frame_cache_first() {
    assert_eq!(size_of::<Unhooked>(), 0);
    assert!(<Unhooked as Hooks>::previews_from_cache());
    crate::decoder::preview::hooks::set_from_cache(false);
    assert!(!<hooks::Hooked as Hooks>::previews_from_cache());
    crate::decoder::preview::hooks::set_from_cache(true);
    assert!(<hooks::Hooked as Hooks>::previews_from_cache());
}

/// Previews look first in the cache of the player's file, and in none
/// where its hooks say not to.
#[test]
fn previews_look_in_the_players_frame_cache_unless_its_hooks_say_not() {
    let fixture = crate::testing::fixture("clip.mp4");
    let player = Player::open(Source::File(fixture), None, stepped(false, false));
    let cache = previews_from(player.frame_cache()).expect("the player's");
    assert!(Arc::ptr_eq(cache, player.frame_cache()));
    crate::decoder::preview::hooks::set_from_cache(false);
    assert!(previews_from(player.frame_cache()).is_none());
}

#[test]
fn previews_stop_once_the_player_is_let_go_of() {
    // Its previews decode, not looking in the cache it fills paused.
    crate::decoder::preview::hooks::set_from_cache(false);
    let fixture = crate::testing::fixture("clip.mp4");
    let mut player = Player::open(Source::File(fixture), None, stepped(false, false));
    shown_till_landed(&mut player);
    let exact = previewed(&mut player, 0.5);
    assert!(matches!(exact, Previewed::Exact(_)), "{exact:?}");
    let thread = player.preview_thread().unwrap();
    assert!(thread.holds_decoder());
    drop(player);
    until(|| !thread.is_running() && !thread.holds_decoder());
}

#[test]
fn a_player_opened_with_previews_off_has_none_till_theyre_turned_on() {
    let fixture = crate::testing::fixture("clip.mp4");
    let off = PlayerOptions {
        previews: false,
        ..stepped(false, false)
    };
    let mut player = Player::open(Source::File(fixture), None, off);
    shown_till_landed(&mut player);
    assert!(player.has_video() && !player.has_previews());
    player.set_previews(false);
    assert!(!player.has_previews(), "off still");
    assert!(matches!(player.preview_at(0.5), Previewed::Nothing));
    player.set_previews(true);
    assert!(player.has_previews(), "on");
    let exact = previewed(&mut player, 0.5);
    assert!(matches!(exact, Previewed::Exact(_)), "{exact:?}");

    // A stream has none, turned on or not.
    let path = crate::testing::fixture("clip.mp4");
    let addr = http::serve(path.parent().unwrap().to_path_buf(), None);
    let source = Source::parse_url(&format!("http://{addr}/clip.mp4")).unwrap();
    let mut stream = Player::open(source, None, stepped(false, false));
    ticked_till(&mut stream, |stream| {
        stream.is_known() || stream.error().is_some()
    });
    assert!(stream.has_video(), "{:?}", stream.error());
    stream.set_previews(true);
    assert!(!stream.has_previews());
}

#[test]
fn previews_turned_off_while_it_plays_stop_and_let_go_of_what_they_hold() {
    // Its previews decode, not looking in the cache it fills paused.
    crate::decoder::preview::hooks::set_from_cache(false);
    let fixture = crate::testing::fixture("clip.mp4");
    // Playing, looped, as it plays on past its 2 s.
    let mut player = Player::open(Source::File(fixture), None, stepped(true, true));
    shown_till_landed(&mut player);
    let exact = previewed(&mut player, 0.5);
    assert!(matches!(exact, Previewed::Exact(_)), "{exact:?}");
    let thread = player.preview_thread().unwrap();
    assert!(thread.holds_decoder());

    player.set_previews(false);
    assert!(!player.has_previews());
    until(|| !thread.is_running() && !thread.holds_decoder());
    let none = player.preview_at(1.5);
    assert!(matches!(none, Previewed::Nothing), "{none:?}");
    assert!(!thread.is_running(), "nor started again");
    // It plays on.
    let shown = player.frame_pts();
    let moved = play_on(&mut player, None, FRAME, |player, _| {
        player.frame_pts() != shown
    });
    assert!(moved && player.is_playing(), "{:?}", player.error());

    player.set_previews(true);
    assert!(player.has_previews(), "on again");
    let exact = previewed(&mut player, 1.5);
    assert!(matches!(exact, Previewed::Exact(_)), "{exact:?}");
    assert!(!thread.is_running(), "the old one stays stopped");
}

#[test]
fn a_file_sought_as_it_opens_shows_the_frame_sought_first() {
    // As a block resumes one: opened, then sought at once, between
    // clip.mp4's keyframes at 0 and 1 s, its frames 0.04 s apart.
    for autoplay in [false, true] {
        let source = Source::File(crate::testing::fixture("clip.mp4"));
        let mut player = Player::open(source, None, stepped(autoplay, false));
        player.seek(Seconds(1.5));
        let mut first = None;
        ticked_till(&mut player, |player| {
            first = first.or(player.frame_pts());
            first.is_some() || player.error().is_some()
        });
        let first = first.expect("a frame shown");
        // The frame there, playing or not: its time stands still till
        // it's stepped.
        assert!(
            (1.48..1.49).contains(&first),
            "first showed {first}, playing: {autoplay}"
        );
    }
}

/// How long a test's player is paused with nothing to do before its
/// decoder rests.
const REST: Duration = Duration::from_millis(200);

/// `fixture` open paused on a time of its own, its sound to `mixer`, its
/// decoder resting after `REST`, the frames kept going after `pictures`,
/// its search for the files beside it done, and shown at `time`: the
/// frame shown.
fn resting_at(fixture: &str, mixer: &Arc<Mixer>, pictures: Duration, time: f64) -> (Player, i64) {
    let path = crate::testing::fixture(fixture);
    let mut player = Player::open(
        Source::File(path),
        Some(mixer.clone()),
        stepped(false, false),
    );
    player.shared.rest_after(REST, pictures);
    shown_till_landed(&mut player);
    searched(&player);
    player.seek(Seconds(time));
    let at = *shown_till_landed(&mut player).last().unwrap();
    rested(&mut player);
    (player, at)
}

/// Step the time of `player`, paused, on by `by` once its decoder has
/// looked again at all it has to do, ticking it till it has looked at the
/// time again: whether it rests then. Stepped on in the middle of a
/// packet, past its slowing, the decoder would take the step as what
/// decoding the packet took, as it does any time stepped meanwhile, and
/// find waking slow.
fn rests_after(player: &mut Player, by: Duration) -> bool {
    looked_again(player);
    time_of(player).step(by);
    looked_again(player);
    player.shared.is_resting()
}

/// Step the time of `player`, paused, on a `REST` at a time till its
/// decoder rests, ten steps at most.
#[track_caller]
fn rested(player: &mut Player) {
    let rested = (0..10).any(|_| rests_after(player, REST));
    assert!(rested, "never rested: {:?}", player.error());
}

/// Play `player` on from paused, a `STEP` at a time once it has what's
/// due, its sound mixed by `mixer` as it's heard: how many steps it took
/// for its clock to move.
#[track_caller]
fn steps_till_moved(player: &mut Player, mixer: &Mixer) -> usize {
    let from = player.position();
    player.play();
    let mut steps = 0;
    let moved = play_on(player, Some(mixer), STEP, |player, _| {
        let moved = player.position() > from;
        steps += usize::from(!moved);
        moved
    });
    assert!(moved, "never moved: {:?}", player.error());
    steps
}

/// Play `player` on for `steps` `STEP`s, as `play_on` does, its sound
/// mixed by `mixer` as it's heard: each frame it shows, by number, from
/// the one shown as it starts; and the longest silence in its sound from
/// the first heard to the last, in frames.
fn played_for(player: &mut Player, mixer: &Mixer, steps: usize) -> (Vec<i64>, usize) {
    let mut shown: Vec<i64> = Vec::new();
    let (mut heard, mut silence, mut longest, mut taken) = (false, 0, 0, 0);
    play_on(player, Some(mixer), STEP, |player, sound| {
        for frame in sound {
            if frame[0] == 0.0 {
                silence += 1;
            } else {
                if heard {
                    longest = longest.max(silence);
                }
                (heard, silence) = (true, 0);
            }
        }
        if let Some(frame) = frame_number(player)
            && shown.last() != Some(&frame)
        {
            shown.push(frame);
        }
        taken += 1;
        taken > steps
    });
    (shown, longest)
}

/// How far `player` plays on in `seconds` at `speed`, as the time stepped
/// says, but for the rounding of a clock read in nanoseconds.
#[track_caller]
fn moved_as_stepped(from: f64, player: &Player, seconds: f64, speed: f64) {
    let moved = player.position() - from;
    assert!(
        (moved - seconds * speed).abs() < 1e-6,
        "{moved} s on in {seconds} s at {speed}x"
    );
}

#[test]
fn played_after_resting_its_clock_moves_as_soon_as_awake() {
    let mixer = Mixer::patient(48_000);
    let (mut resting, _) = resting_at("clip.mp4", &mixer, Duration::from_secs(60), 1.5);
    let awake_mixer = Mixer::patient(48_000);
    let path = crate::testing::fixture("clip.mp4");
    let mut awake = Player::open(
        Source::File(path),
        Some(awake_mixer.clone()),
        stepped(false, false),
    );
    awake.seek(Seconds(1.5));
    shown_till_landed(&mut awake);
    // Playing the frames queued while it wakes: its first step on.
    let rested = steps_till_moved(&mut resting, &mixer);
    let woke = steps_till_moved(&mut awake, &awake_mixer);
    assert_eq!((rested, woke), (1, 1));
}

#[test]
fn played_after_resting_it_plays_on_from_the_frame_shown_its_sound_in_step() {
    let mixer = Mixer::patient(48_000);
    let (mut player, at) = resting_at("clip.mp4", &mixer, Duration::from_secs(60), 0.5);
    assert_eq!(at, 12);
    assert_eq!(frame_number(&player), Some(at), "the frame shown stays");
    let from = player.position();

    player.play();
    let (shown, gap) = played_for(&mut player, &mixer, 100);
    // Every frame in turn from the one shown, none passed over as it
    // woke: from 0.5 s to 1.5 s.
    assert_eq!(shown, (at..=37).collect::<Vec<_>>());
    assert!(!player.shared.is_resting());
    // The clock moves with the sound, heard on without a gap, and the
    // picture with it.
    assert_eq!(gap, 0, "a gap of {gap} frames in its sound");
    moved_as_stepped(from, &player, 1.0, 1.0);
    let shown = player.frame_pts().unwrap();
    let late = player.position() - shown;
    assert!(
        (0.0..0.04).contains(&late),
        "{shown} at {}",
        player.position()
    );
}

#[test]
fn a_seek_skip_or_step_after_resting_shows_its_frame_and_a_speed_change_plays_at_it() {
    let mixer = Mixer::patient(48_000);
    let (mut player, at) = resting_at("clip.mp4", &mixer, Duration::from_secs(60), 0.5);
    assert_eq!(at, 12);
    player.seek(Seconds(1.2));
    assert_eq!(*shown_till_landed(&mut player).last().unwrap(), 30);
    assert!(!player.shared.is_resting());

    // A skip lands where it lands awake.
    let path = crate::testing::fixture("clip.mp4");
    let mut awake = Player::open(Source::File(path), None, stepped(false, false));
    awake.seek(Seconds(1.2));
    shown_till_landed(&mut awake);
    awake.seek_by(Seconds(-0.8));
    let skipped = *shown_till_landed(&mut awake).last().unwrap();
    rested(&mut player);
    player.seek_by(Seconds(-0.8));
    assert_eq!(*shown_till_landed(&mut player).last().unwrap(), skipped);

    // Steps on a frame at a time, past the frames queued as it rested,
    // without a seek, as awake.
    rested(&mut player);
    let serial = player.shared.serial();
    let mut stepped = skipped;
    for _ in 0..20 {
        step_to_frame(&mut player, stepped + 1);
        stepped = *shown_till_landed(&mut player).last().unwrap();
    }
    assert_eq!(stepped, skipped + 20);
    assert_eq!(player.shared.serial(), serial, "no seek");
    assert!(!player.shared.is_resting());

    // Faster: still resting till it plays, then twice as fast.
    player.seek(Seconds(0.5));
    shown_till_landed(&mut player);
    rested(&mut player);
    player.set_speed(2.0);
    assert!(player.shared.is_resting(), "woken by a speed change");
    let from = player.position();
    player.play();
    let (shown, _) = played_for(&mut player, &mixer, 40);
    assert_eq!(shown.first(), Some(&at));
    moved_as_stepped(from, &player, 0.4, 2.0);
}

#[test]
fn paused_and_played_faster_than_it_rests_it_never_does_and_plays_on() {
    let mixer = Mixer::patient(48_000);
    let path = crate::testing::fixture("clip-one-key.mp4");
    let mut player = Player::open(
        Source::File(path),
        Some(mixer.clone()),
        stepped(true, false),
    );
    player.shared.rest_after(REST, Duration::from_secs(60));
    let (shown, _) = played_for(&mut player, &mixer, 20);
    assert!(!shown.is_empty());
    // Paused for half the rest each time, over twice as long as it, its
    // decoder looking at the time as it's paused and as it steps.
    for _ in 0..6 {
        player.pause();
        looked_again(&mut player);
        let at = frame_number(&player);
        assert!(!rests_after(&mut player, REST / 2), "rested");
        assert_eq!(frame_number(&player), at, "moved paused");
        player.play();
        played_for(&mut player, &mixer, 5);
    }
    // And played the moment it rests.
    player.pause();
    rested(&mut player);
    let from = player.position();
    player.play();
    player.pause();
    player.play();
    played_for(&mut player, &mixer, 50);
    moved_as_stepped(from, &player, 0.5, 1.0);
    // Played from the frames queued as it rested, while its decoder
    // wakes: awake once that has looked again.
    looked_again(&mut player);
    assert!(!player.shared.is_resting());
}

#[test]
fn paused_where_waking_would_take_too_long_it_never_rests_and_where_its_quick_it_does() {
    let mixer = Mixer::patient(48_000);
    // Its one keyframe a hundred frames back.
    let path = crate::testing::fixture("clip-one-key.mp4");
    let mut player = Player::open(
        Source::File(path),
        Some(mixer.clone()),
        stepped(false, false),
    );
    player.shared.rest_after(REST, Duration::from_secs(60));
    player.shared.wake_within(Duration::ZERO);
    // Each packet takes a millisecond of its time to decode, so waking it
    // a hundred frames from its keyframe takes some.
    player.shared.slow_decoding(TAKING_STEP);
    shown_till_landed(&mut player);
    player.seek(Seconds(4.0));
    let at = *shown_till_landed(&mut player).last().unwrap();
    // Paused five times as long as it rests after, its decoder looking
    // at the time each half of that.
    for _ in 0..10 {
        assert!(
            !rests_after(&mut player, REST / 2),
            "rested though slow to wake"
        );
    }
    assert!(player.shared.frames().is_some_and(|f| !f.is_empty()));
    assert_eq!(steps_till_moved(&mut player, &mixer), 1);

    // Quick enough to wake, it rests.
    player.pause();
    player.shared.wake_within(Duration::from_secs(1));
    rested(&mut player);
    assert!(frame_number(&player).is_some_and(|shown| shown >= at));
}

#[test]
fn paused_while_its_decoder_is_held_in_the_middle_of_a_packet_it_rests_where_waking_is_quick() {
    let mixer = Mixer::patient(48_000);
    // Its one keyframe a hundred frames back, each packet on to where it
    // lands taking two milliseconds of its time to decode: waking it
    // there takes some, under half what the frames it queues last.
    let path = crate::testing::fixture("clip-one-key.mp4");
    let mut player = Player::open(Source::File(path), Some(mixer), stepped(false, false));
    player.shared.rest_after(REST, Duration::from_secs(60));
    player.shared.wake_within(Duration::from_secs(1));
    player.shared.slow_decoding(2 * TAKING_STEP);
    shown_till_landed(&mut player);
    player.seek(Seconds(4.0));
    let at = *shown_till_landed(&mut player).last().unwrap();
    // Held in the middle of the next packet it decodes, past its slowing,
    // as a busy machine holds it, the packets after it decoded at once;
    // let on once it's rung.
    looked_again(&mut player);
    let gate = Arc::new(Gate::default());
    player.shared.hold_decoding(gate.clone());
    time_of(&player).step(2 * TAKING_STEP);
    gate.wait_reached(1);
    player.shared.slow_decoding(Duration::ZERO);
    player.shared.open_when_rung(gate);
    rested(&mut player);
    assert_eq!(frame_number(&player), Some(at));
}

/// A player of a silent clip with one keyframe, landed at 4 s with a
/// frame queued past the one shown, playing, its decoder held in the
/// middle of a packet till it's rung. Each packet on to where it lands
/// took two milliseconds of its time to decode: waking it there takes
/// some, under half what the frames it queues last.
fn playing_held_in_a_packet() -> Player {
    let path = crate::testing::fixture("clip-one-key.mp4");
    let mut player = Player::open(Source::File(path), None, stepped(false, false));
    player.shared.rest_after(REST, Duration::from_secs(60));
    player.shared.wake_within(Duration::from_secs(1));
    player.shared.slow_decoding(2 * TAKING_STEP);
    shown_till_landed(&mut player);
    player.seek(Seconds(4.0));
    shown_till_landed(&mut player);
    let shown = player.frame_pts().unwrap();
    let ahead = ticked_on(&mut player, Duration::from_secs(1), |player| {
        player.shared.queued_until() > Some(shown)
    });
    assert!(ahead, "nothing queued past {shown}");
    // Held in the middle of the next packet it decodes, past its slowing,
    // the packets after it decoded at once.
    looked_again(&mut player);
    let gate = Arc::new(Gate::default());
    player.shared.hold_decoding(gate.clone());
    time_of(&player).step(2 * TAKING_STEP);
    gate.wait_reached(1);
    player.shared.slow_decoding(Duration::ZERO);
    player.shared.open_when_rung(gate);
    player.play();
    player
}

#[test]
fn played_on_while_its_decoder_is_held_in_the_middle_of_a_packet_it_rests_where_waking_is_quick() {
    let mut player = playing_held_in_a_packet();
    // Played on a step as long as a rest, then paused.
    played_steps(&mut player, None, REST, 1);
    player.pause();
    rested(&mut player);
}

#[test]
fn stepped_on_while_its_decoder_is_held_in_the_middle_of_a_packet_it_rests_where_waking_is_quick() {
    let mut player = playing_held_in_a_packet();
    let time = time_of(&player);
    step(&mut player, &time, REST);
    player.pause();
    rested(&mut player);
}

#[test]
fn stepped_on_heard_while_its_decoder_is_held_in_a_packet_it_rests_where_waking_is_quick() {
    let mut player = playing_held_in_a_packet();
    let time = time_of(&player);
    step_heard(&mut player, &time, &Mixer::patient(48_000), REST);
    player.pause();
    rested(&mut player);
}

#[test]
fn several_players_paused_at_once_each_rest_and_play_on_from_their_frame() {
    // On one time, playing to one mixer.
    let (mixer, time) = (Mixer::patient(48_000), time_of_its_own());
    let mut players: Vec<(Player, i64)> = [
        ("clip.mp4", 1.5),
        ("clip-one-key.mp4", 2.0),
        ("clip.mp4", 0.5),
    ]
    .into_iter()
    .map(|(fixture, at)| {
        let path = crate::testing::fixture(fixture);
        let options = PlayerOptions {
            time: time.clone(),
            ..stepped(false, false)
        };
        let mut player = Player::open(Source::File(path), Some(mixer.clone()), options);
        player.shared.rest_after(REST, Duration::from_secs(60));
        player.seek(Seconds(at));
        let at = *shown_till_landed(&mut player).last().unwrap();
        (player, at)
    })
    .collect();
    // The time steps a `REST` at a time, each decoder looking at it.
    let all = (0..10).any(|_| {
        time.step(REST);
        let resting = (players.iter_mut())
            .map(|(player, _)| {
                looked_again(player);
                player.shared.is_resting()
            })
            .filter(|&resting| resting)
            .count();
        resting == players.len()
    });
    assert!(all, "not all rested");
    for (player, _) in &mut players {
        player.play();
    }
    // Played on together, a `STEP` at a time once each has what's due,
    // their sound mixed as it's heard.
    let mut buffer = vec![0.0f32; 480 * 2];
    let moved = (0..100).any(|_| {
        for (player, _) in &mut players {
            caught_up(player, STEP);
        }
        mixer.mix(&mut buffer, 0.0, time.now());
        time.step(STEP);
        let moved = (players.iter_mut())
            .map(|(player, at)| {
                player.tick();
                frame_number(player).is_some_and(|shown| shown > *at)
            })
            .filter(|&moved| moved)
            .count();
        moved == players.len()
    });
    assert!(moved, "not all played on");
    for (player, at) in &players {
        assert_eq!(frame_number(player), Some(*at + 1), "on from {at}");
    }
}

#[test]
fn warmed_as_the_pointer_comes_it_wakes_showing_the_same_frame() {
    let mixer = Mixer::patient(48_000);
    let (mut player, at) = resting_at("clip.mp4", &mixer, Duration::from_secs(60), 1.5);
    player.warm();
    assert_eq!(*shown_till_landed(&mut player).last().unwrap(), at);
    ticked_till(&mut player, |player| !player.shared.is_resting());
    // Warmed awake, it neither seeks nor rests for a while.
    let serial = player.shared.serial();
    player.warm();
    assert_eq!(player.shared.serial(), serial, "sought awake");
    assert_eq!(steps_till_moved(&mut player, &mixer), 1);
}

#[test]
fn played_out_and_warmed_it_plays_again_from_the_start() {
    let mixer = Mixer::patient(48_000);
    let path = crate::testing::fixture("clip.mp4");
    let mut player = Player::open(
        Source::File(path),
        Some(mixer.clone()),
        stepped(false, false),
    );
    player.shared.rest_after(REST, Duration::from_secs(60));
    shown_till_landed(&mut player);
    player.seek(Seconds(1.8));
    shown_till_landed(&mut player);
    player.play();
    let ended = play_on(&mut player, Some(&mixer), STEP, |player, _| {
        player.has_played_out()
    });
    assert!(ended, "{:?}", player.error());
    rested(&mut player);
    player.warm();
    assert!(player.has_played_out(), "moved by warming");
    player.play();
    shown_till_landed(&mut player);
    assert_eq!(player.position(), 0.0, "played on from its start");
}

#[test]
fn resting_a_while_longer_it_lets_go_of_the_frames_kept_but_those_queued() {
    let mixer = Mixer::patient(48_000);
    let pictures = Duration::from_millis(300);
    let (mut player, at) = resting_at("clip.mp4", &mixer, pictures, 1.5);
    let cache = player.frame_cache().clone();
    assert!(!cache.is_empty(), "kept while paused");
    // Kept till it's rested that long, from the step it rested at.
    rests_after(&mut player, pictures - STEP);
    assert!(!cache.is_empty(), "let go of early");
    rests_after(&mut player, STEP);
    assert!(cache.is_empty(), "{} kept", cache.len());
    assert_eq!(frame_number(&player), Some(at));
    // Taken again for once it's next ticked.
    player.tick();
    assert_eq!(cache.taker(player.joined.taker), Some(None), "taken");
    // Decoded again for a seek back onto it.
    player.step_to(Seconds(1.46));
    assert_eq!(*shown_till_landed(&mut player).last().unwrap(), 36);
    player.play();
    let (shown, _) = played_for(&mut player, &mixer, 30);
    assert_eq!(shown.first(), Some(&36));
}

#[test]
fn kept_awake_or_a_stream_it_never_rests() {
    // On one time, which both decoders look at as it steps.
    let (mixer, time) = (Mixer::patient(48_000), time_of_its_own());
    let options = PlayerOptions {
        time: time.clone(),
        ..stepped(false, false)
    };
    let path = crate::testing::fixture("clip.mp4");
    let mut kept = Player::open(
        Source::File(path.clone()),
        Some(mixer.clone()),
        options.clone(),
    );
    kept.shared.rest_after(REST, Duration::from_secs(60));
    kept.stay_awake(true);
    let addr = http::serve(path.parent().unwrap().to_path_buf(), None);
    let source = Source::parse_url(&format!("http://{addr}/clip.mp4")).unwrap();
    let mut stream = Player::open(source, Some(mixer.clone()), options);
    stream.shared.rest_after(REST, Duration::from_secs(60));
    shown_till_landed(&mut kept);
    shown_till_landed(&mut stream);
    // Paused five times as long as they rest after.
    looked_again(&mut kept);
    looked_again(&mut stream);
    for _ in 0..10 {
        time.step(REST / 2);
        for player in [&mut kept, &mut stream] {
            looked_again(player);
        }
        assert!(
            !kept.shared.is_resting() && !stream.shared.is_resting(),
            "kept {}, stream {}",
            kept.shared.is_resting(),
            stream.shared.is_resting()
        );
    }

    kept.stay_awake(false);
    rested(&mut kept);
}

/// Rested, its decoder sleeps only till the frames kept are to go; then
/// till something rings it, with no time to wake at. A seek then shows
/// its frame, waking it.
#[test]
fn rested_and_let_go_its_decoder_sleeps_till_rung() {
    let mixer = Mixer::patient(48_000);
    let pictures = Duration::from_secs(60);
    let (mut player, at) = resting_at("clip.mp4", &mixer, pictures, 1.5);
    looked_again(&mut player);
    assert_eq!(player.shared.sleeps_at_most(), Some(pictures), "to let go");
    let cache = player.frame_cache().clone();
    rests_after(&mut player, pictures);
    assert!(cache.is_empty(), "{} kept", cache.len());
    assert_eq!(player.shared.sleeps_at_most(), None, "till rung");
    player.seek(Seconds(0.5));
    let shown = shown_till_landed(&mut player);
    assert!(shown.last().is_some_and(|&frame| frame < at), "{shown:?}");
}

/// Kept awake, paused with nothing to do, its decoder sleeps only till
/// the frames kept go all the same; then till something rings it. No
/// subtitle file is beside the video: read once it plays, one would be
/// something to do.
#[test]
fn kept_awake_and_let_go_its_decoder_sleeps_till_rung() {
    let mixer = Mixer::patient(48_000);
    let path = crate::testing::fixture("clip-one-key.mp4");
    let mut player = Player::open(
        Source::File(path),
        Some(mixer.clone()),
        stepped(false, false),
    );
    let pictures = Duration::from_secs(60);
    player.shared.rest_after(REST, pictures);
    player.stay_awake(true);
    shown_till_landed(&mut player);
    searched(&player);
    looked_again(&mut player);
    let most = player.shared.sleeps_at_most();
    assert!(most.is_some_and(|most| most <= REST + pictures), "{most:?}");
    rests_after(&mut player, REST + pictures);
    assert_eq!(player.shared.sleeps_at_most(), None, "till rung");
}

/// Step the time of `player` on a millisecond at a time, each once it has
/// settled (`settled`), till `done`, for `most` of its time at most:
/// whether it was done. `done` looks at it after each tick.
fn ticked_on(
    player: &mut Player,
    most: Duration,
    mut done: impl FnMut(&mut Player) -> bool,
) -> bool {
    let time = time_of(player);
    let steps = most.div_duration_f64(TAKING_STEP).round() as usize;
    for step in 0..=steps {
        if step > 0 {
            time.step(TAKING_STEP);
        }
        if settled(player, &mut done) {
            return true;
        }
    }
    false
}

/// Tick `player` as its time steps on by `ticking` (`ticked_on`), noting
/// each frame it shows by number in `shown`, each one asked for by then,
/// one of `asked`.
#[track_caller]
fn note_shown(player: &mut Player, ticking: Duration, shown: &mut Vec<i64>, asked: &[i64]) {
    ticked_on(player, ticking, |player| {
        noted(player, shown, asked);
        false
    });
}

/// Note the frame `player` shows by number in `shown`, if it's another,
/// one of `asked`.
#[track_caller]
fn noted(player: &Player, shown: &mut Vec<i64>, asked: &[i64]) {
    if let Some(frame) = frame_number(player)
        && shown.last() != Some(&frame)
    {
        assert!(asked.contains(&frame), "showed {frame}, of {asked:?}");
        shown.push(frame);
    }
}

/// Tick `player` as its time steps on till it shows `frame`, noting each
/// frame it shows as `note_shown` does, the one shown now too: one kept
/// shows at once.
#[track_caller]
fn shown_till(player: &mut Player, frame: i64, shown: &mut Vec<i64>, asked: &[i64]) {
    let showed = ticked_on(player, Duration::from_secs(10), |player| {
        noted(player, shown, asked);
        frame_number(player) == Some(frame)
    });
    assert!(showed, "never showed {frame}: {shown:?}");
}

/// Halfway through frame `frame` of a fixture, at 25 frames a second.
fn mid(frame: i64) -> f64 {
    (frame as f64 + 0.5) / 25.0
}

/// Let go of the bar at frame `frame` of `fixture`: the frame there shows,
/// its pixels those an exact seek there shows.
#[track_caller]
fn let_go_at(player: &mut Player, fixture: &Path, frame: i64) {
    let time = mid(frame);
    player.slow_decoding(Duration::ZERO);
    player.seek(Seconds(time));
    shown_till_landed(player);
    assert_eq!(frame_number(player), Some(frame));
    assert_eq!(player.position(), time);
    let mut sought = Player::open(Source::File(fixture.into()), None, stepped(false, false));
    shown_till_landed(&mut sought);
    sought.seek(Seconds(time));
    shown_till_landed(&mut sought);
    assert_eq!(frame_number(&sought), Some(frame));
    assert!(pixels(player.frame()) == pixels(sought.frame()));
}

/// Scrub `player` to each frame in turn of `frames`, as a drag goes back
/// and forth, each showing before the next, nothing else between.
#[track_caller]
fn back_and_forth(player: &mut Player, frames: &[i64]) {
    let (mut asked, mut shown) = (Vec::new(), Vec::from_iter(frame_number(player)));
    for &frame in frames {
        player.scrub(Seconds(mid(frame)));
        asked.push(frame);
        shown_till(player, frame, &mut shown, &asked);
    }
    let before: Vec<i64> = shown.iter().skip(1).copied().collect();
    assert_eq!(before, frames, "{shown:?}");
}

#[test]
fn back_and_forth_across_a_spot_far_from_its_keyframe_shows_each_frame_alone() {
    let fixture = crate::testing::fixture("clip-one-key.mp4");
    let mut player = Player::open(Source::File(fixture.clone()), None, stepped(false, false));
    assert_eq!(shown_till_landed(&mut player), [0]);
    player.slow_decoding(Duration::from_millis(3));
    // Each going back decodes from the keyframe at 0, three seconds back,
    // and the frame shown is nearer: it isn't shown.
    back_and_forth(&mut player, &[75, 74, 76, 73, 77, 72]);
    let_go_at(&mut player, &fixture, 72);
}

#[test]
fn back_and_forth_across_a_keyframe_shows_each_frame_alone() {
    let fixture = crate::testing::fixture("clip.mp4");
    let mut player = Player::open(Source::File(fixture.clone()), None, stepped(false, false));
    assert_eq!(shown_till_landed(&mut player), [0]);
    player.slow_decoding(Duration::from_millis(3));
    // Its keyframes are at 0 and 1 s, frames 0 and 25.
    back_and_forth(&mut player, &[24, 26, 23, 27, 24, 25]);
    let_go_at(&mut player, &fixture, 25);
}

#[test]
fn a_drag_faster_than_frames_decode_shows_frames_on_its_way_each_where_it_was_then() {
    let fixture = crate::testing::fixture("clip-one-key.mp4");
    let mut player = Player::open(Source::File(fixture.clone()), None, stepped(false, false));
    assert_eq!(shown_till_landed(&mut player), [0]);
    // Decoded at 125 frames a second of its time, dragged on at 250,
    // ahead of where it decodes but not far, as a hand moves it.
    player.slow_decoding(Duration::from_millis(8));
    let (mut asked, mut shown) = (Vec::new(), vec![0]);
    for frame in (5..=145).step_by(2) {
        player.scrub(Seconds(mid(frame)));
        asked.push(frame);
        note_shown(&mut player, Duration::from_millis(8), &mut shown, &asked);
    }
    shown_till(&mut player, 145, &mut shown, &asked);
    assert!(shown.is_sorted(), "{shown:?}");
    assert!(shown.len() >= 5, "only {shown:?} on its way");
    let_go_at(&mut player, &fixture, 145);
}

/// Its demux thread carrying out a seek is work under way, however long
/// the machine takes: its decoder, waiting for the seek to land, isn't
/// idle however often it waits, and a test's time doesn't move on for
/// it. Once the seek lands, it decodes to the frame, and is. It seeks
/// exactly: a scrub to a frame kept shows that frame with no seek.
#[test]
fn a_decoder_waiting_for_its_seek_to_land_is_not_idle() {
    let fixture = crate::testing::fixture("clip-one-key.mp4");
    let mut player = Player::open(Source::File(fixture), None, stepped(false, false));
    assert_eq!(shown_till_landed(&mut player), [0]);
    // Held as a busy machine holds it.
    let seek = Arc::new(Gate::working());
    player.shared().hold_seeking(Arc::clone(&seek));
    player.seek(Seconds(mid(140)));
    seek.wait_reached(1);
    assert!(player.shared().seek_on_its_way());
    // Rung twice, it waits twice more for its seek.
    let (from, waited) = (player.decoder_idle_waits(), player.decoder_waits());
    for waits in [waited + 1, waited + 2] {
        player.shared().ring();
        until(|| player.decoder_waits() >= waits);
    }
    assert!(!idle(&player, from), "idle while its seek is on its way");
    seek.open();
    looked_again(&mut player);
    assert!(!player.shared().seek_on_its_way());
    assert_eq!(frame_number(&player), Some(140));
}

/// Its demux thread reading its file on is work under way, however long
/// the machine takes: its decoder, waiting for the packets to its seek's
/// frame, isn't idle however often it waits, and a test's time doesn't
/// move on for it. Once they're read, it decodes to the frame, and is.
#[test]
fn a_decoder_waiting_for_its_file_to_be_read_is_not_idle() {
    let fixture = crate::testing::fixture("clip-one-key.mp4");
    let mut player = Player::open(Source::File(fixture), None, stepped(false, false));
    assert_eq!(shown_till_landed(&mut player), [0]);
    // Its one keyframe is at 0: it reads 141 packets of its picture to
    // frame 140, a second ahead at a time. A read past where the seek
    // lands held, as a slow disk holds it.
    let read = Arc::new(Gate::working());
    player.shared().hold_reading(30, Arc::clone(&read));
    player.seek(Seconds(mid(140)));
    read.wait_reached(1);
    assert!(!player.shared().seek_on_its_way(), "landed");
    assert!(player.shared().demuxing());
    // Rung twice, it waits twice more for the packets.
    let (from, waited) = (player.decoder_idle_waits(), player.decoder_waits());
    for waits in [waited + 1, waited + 2] {
        player.shared().ring();
        until(|| player.decoder_waits() >= waits);
    }
    assert!(!idle(&player, from), "idle while its file is read");
    read.open();
    looked_again(&mut player);
    assert!(!player.shared().demuxing());
    assert_eq!(frame_number(&player), Some(140));
}

/// Its decoder taking the time a test slowed it by isn't idle while its
/// demux thread reads its file on: what's read meanwhile would come later
/// than it does, its time moved on. Once read as far ahead as it may, it
/// is, still taking its time.
#[test]
fn a_decoder_taking_its_time_while_its_file_is_read_is_not_idle() {
    let fixture = crate::testing::fixture("clip-one-key.mp4");
    let mut player = Player::open(Source::File(fixture), None, stepped(false, false));
    assert_eq!(shown_till_landed(&mut player), [0]);
    // Done decoding ahead: slowed in the middle of that, it would wait
    // there for its time, and not take the seek.
    looked_again(&mut player);
    // Each packet of its picture takes its time, and a read after the
    // seek is held, as a slow disk holds it.
    player.slow_decoding(Duration::from_millis(20));
    let read = Arc::new(Gate::working());
    player.shared().hold_reading(5, Arc::clone(&read));
    player.seek(Seconds(mid(140)));
    read.wait_reached(1);
    until(|| player.shared().taking());
    assert!(player.shared().demuxing());
    let from = player.decoder_idle_waits();
    assert!(!idle(&player, from), "idle while its file is read");
    read.open();
    until(|| !player.shared().demuxing());
    assert!(player.shared().taking());
    assert!(idle(&player, from), "read as far ahead as it may");
}

#[test]
fn far_past_its_keyframe_a_scrub_shows_the_keyframe_while_its_frame_decodes() {
    let fixture = crate::testing::fixture("clip-one-key.mp4");
    let mut player = Player::open(Source::File(fixture.clone()), None, stepped(false, false));
    assert_eq!(shown_till_landed(&mut player), [0]);
    player.seek(Seconds(mid(140)));
    assert_eq!(shown_till_landed(&mut player), [0, 140]);
    // Its one keyframe is at 0: decoding to 2 s takes 0.25 s.
    player.slow_decoding(Duration::from_millis(5));
    let mut shown = vec![140];
    player.scrub(Seconds(mid(50)));
    shown_till(&mut player, 50, &mut shown, &[0, 50]);
    assert_eq!(shown, [140, 0, 50], "the keyframe, then its own");
    // Near the keyframe, its own alone; on from there, decoded on.
    player.scrub(Seconds(mid(10)));
    shown_till(&mut player, 10, &mut shown, &[10]);
    player.scrub(Seconds(mid(40)));
    shown_till(&mut player, 40, &mut shown, &[40]);
    assert_eq!(shown, [140, 0, 50, 10, 40]);
    let_go_at(&mut player, &fixture, 40);
}

/// A drag that went on and came back holds still: a frame of a scrub
/// before, further from where it holds than the frame shown, doesn't show
/// on its way, as the frame shown is a later scrub's, kept. Neither one
/// carried over to the scrub where it holds, nor one it waited for.
#[test]
fn held_still_a_drag_shows_no_frame_of_a_scrub_before_further_off_than_the_one_shown() {
    let fixture = crate::testing::fixture("clip-one-key.mp4");
    let mut player = Player::open(Source::File(fixture.clone()), None, stepped(false, false));
    assert_eq!(shown_till_landed(&mut player), [0]);
    // Its one keyframe is at 0. Shown, frame 100 is kept.
    let mut shown = vec![0];
    player.scrub(Seconds(mid(100)));
    shown_till(&mut player, 100, &mut shown, &[0, 100]);
    let queued = |player: &Player| -> Vec<i64> {
        let frames = player.queued().into_iter();
        frames.map(|pts| (pts * 25.0).round() as i64).collect()
    };

    // On to 110, decoded on to it, not shown yet; back to 100, kept, shown
    // at once; and held at 104, the frame at 110 carried over to it, its
    // decoder held in the middle of the keyframe it goes from.
    player.scrub(Seconds(mid(110)));
    until(|| queued(&player) == [110]);
    player.decoder_looked_again();
    player.scrub(Seconds(mid(100)));
    assert_eq!(frame_number(&player), Some(100), "kept");
    let decoding = Arc::new(Gate::default());
    player.shared.hold_decoding(Arc::clone(&decoding));
    player.scrub(Seconds(mid(104)));
    decoding.wait_reached(1);
    assert_eq!(queued(&player), [110], "carried over");
    player.tick();
    assert_eq!(frame_number(&player), Some(100), "not the one carried over");
    decoding.open();
    shown_till(&mut player, 104, &mut shown, &[104]);

    // On to 112, its decoder held in the middle of the first frame it
    // decodes on; back to 104, kept, shown at once; and held at 106,
    // which waits for the frame at 112, then seeks, held.
    let decoding = Arc::new(Gate::default());
    player.shared.hold_decoding(Arc::clone(&decoding));
    player.scrub(Seconds(mid(112)));
    decoding.wait_reached(1);
    player.scrub(Seconds(mid(104)));
    assert_eq!(frame_number(&player), Some(104), "kept");
    let seek = Arc::new(Gate::working());
    player.shared().hold_seeking(Arc::clone(&seek));
    player.scrub(Seconds(mid(106)));
    decoding.open();
    seek.wait_reached(1);
    assert_eq!(queued(&player), [112], "waited for");
    player.tick();
    assert_eq!(frame_number(&player), Some(104), "not the one waited for");
    seek.open();
    shown_till(&mut player, 106, &mut shown, &[106]);
    assert_eq!(shown, [0, 100, 104, 106]);
    let_go_at(&mut player, &fixture, 106);
}

#[test]
fn a_sound_only_file_scrubs_silently_with_no_picture_and_plays_on_once_let_go() {
    let fixture = crate::testing::fixture("tone.m4a");
    let mixer = Mixer::patient(48_000);
    let mut player = Player::open(
        Source::File(fixture),
        Some(mixer.clone()),
        stepped(false, false),
    );
    ticked_till(&mut player, |player| !player.is_buffering());
    for time in [0.6, 0.2, 0.8] {
        player.scrub(Seconds(time));
        player.tick();
        assert_eq!(player.position(), time);
        assert!(!player.is_seeking());
        assert_eq!(player.frame_pts(), None);
        assert_eq!(player.stats().queued_audio, 0.0, "silent");
    }
    player.seek(Seconds(0.5));
    player.play();
    let played = play_on(&mut player, Some(&mixer), STEP, |player, _| {
        player.has_started() && player.position() > 0.55
    });
    assert!(played, "{:?}", player.error());
}

/// Skip `player` by `by`, `times` over, one each `every` of its time, as
/// a key held repeats, ticking meanwhile as its time steps on
/// (`ticked_on`); then till it lands. Each frame shown, by number, from
/// the one shown first.
fn held(player: &mut Player, by: f64, times: usize, every: Duration) -> Vec<i64> {
    held_checking(player, by, times, every, |_| {})
}

/// As `held`, calling `check` with `player` after each tick.
fn held_checking(
    player: &mut Player,
    by: f64,
    times: usize,
    every: Duration,
    mut check: impl FnMut(&Player),
) -> Vec<i64> {
    let mut shown = Vec::from_iter(frame_number(player));
    let mut note = |player: &mut Player| {
        check(player);
        if let Some(frame) = frame_number(player)
            && shown.last() != Some(&frame)
        {
            shown.push(frame);
        }
    };
    for _ in 0..times {
        player.seek_by(Seconds(by));
        ticked_on(player, every, |player| {
            note(player);
            false
        });
    }
    let landed = ticked_on(player, Duration::from_secs(10), |player| {
        note(player);
        !player.is_buffering() && player.seeking_to().is_none()
    });
    assert!(landed, "{shown:?}");
    shown
}

#[test]
fn skips_pressed_faster_than_they_land_each_show_a_frame_and_add_up() {
    let fixture = crate::testing::fixture("clip-one-key.mp4");
    let mut player = Player::open(Source::File(fixture), None, stepped(false, false));
    assert_eq!(shown_till_landed(&mut player), [0]);
    // Its frames to 15 are kept from opening, and show at once. Decoded
    // at 200 frames a second from its one keyframe, at 0, and skipped on
    // about 3 frames each 20 ms, 156 a second; skips of 1/8 s add up
    // exactly, to 2.5 s, its frame 62.
    player.slow_decoding(Duration::from_millis(5));
    let shown = held(&mut player, 0.125, 20, Duration::from_millis(20));
    assert_eq!(player.position(), 2.5, "every skip added up");
    assert_eq!(shown.last(), Some(&62));
    assert!(shown.is_sorted(), "{shown:?}");
    let along = (shown.iter()).filter(|frame| (16..62).contains(*frame));
    assert!(along.count() >= 1, "only {shown:?} on its way");
}

#[test]
fn skips_back_pressed_faster_than_they_land_each_show_a_frame_and_add_up() {
    // Keyframes a second apart: a skip back lands where it's asked.
    let fixture = crate::testing::fixture("clip.mp4");
    let mut player = Player::open(Source::File(fixture), None, stepped(false, false));
    assert_eq!(shown_till_landed(&mut player), [0]);
    player.seek(Seconds(mid(49)));
    assert_eq!(shown_till_landed(&mut player).last(), Some(&49));
    // Decoded at 200 frames a second, skipped back about a frame each
    // 20 ms: 1/32 s skips add up to a second back, the middle of its
    // frame 24.
    player.slow_decoding(Duration::from_millis(5));
    let shown = held(&mut player, -0.03125, 32, Duration::from_millis(20));
    let at = player.position();
    assert!((at - mid(24)).abs() < 1e-9, "every skip added up, at {at}");
    assert_eq!(shown.last(), Some(&24));
    assert!(shown.is_sorted_by(|a, b| a > b), "{shown:?}");
    let along = (shown.iter()).filter(|frame| (25..49).contains(*frame));
    assert!(along.count() >= 2, "only {shown:?} on its way");
}

#[test]
fn skips_held_on_past_the_end_stop_there() {
    let fixture = crate::testing::fixture("clip.mp4");
    let mut player = Player::open(Source::File(fixture), None, stepped(false, false));
    assert_eq!(shown_till_landed(&mut player), [0]);
    player.slow_decoding(Duration::from_millis(5));
    held(&mut player, 0.5, 8, Duration::from_millis(5));
    assert_eq!(Some(player.position()), player.duration());
    assert!(!player.is_playing());
}

#[test]
fn a_sound_only_file_skips_at_once_each_time() {
    let fixture = crate::testing::fixture("tone.m4a");
    let mixer = Mixer::patient(48_000);
    let mut player = Player::open(Source::File(fixture), Some(mixer), stepped(false, false));
    ticked_till(&mut player, |player| !player.is_buffering());
    for step in 1..=4 {
        player.seek_by(Seconds(0.2));
        assert!((player.position() - f64::from(step) * 0.2).abs() < 1e-9);
        assert_eq!(player.seeking_to(), None);
    }
}

#[test]
fn a_step_pressed_while_skips_wait_steps_on_from_where_they_go_once() {
    let fixture = crate::testing::fixture("clip.mp4");
    let mut player = Player::open(Source::File(fixture), None, stepped(false, false));
    assert_eq!(shown_till_landed(&mut player), [0]);
    player.slow_decoding(Duration::from_millis(5));
    player.seek_by(Seconds(0.75));
    player.seek_by(Seconds(0.75));
    let from = player.seeking_to().expect("a skip waiting");
    assert!((from - 1.5).abs() < 1e-9, "{from}");
    player.step_to(Seconds(from + 0.04));
    let shown = shown_till_landed(&mut player);
    let at = player.position();
    assert!((at - 1.54).abs() < 1e-9, "at {at}, shown {shown:?}");
    assert_eq!(shown.last(), Some(&38));
}

#[test]
fn skips_pressed_while_a_step_waits_go_on_from_it() {
    // No B-frames: each frame comes out once its own packet's decoded, 30
    // ms after the one before, so the step goes on to one still decoding.
    let fixture = crate::testing::fixture("clip-one-key.mp4");
    let mut player = Player::open(Source::File(fixture), None, stepped(false, false));
    assert_eq!(shown_till_landed(&mut player), [0]);
    player.slow_decoding(Duration::from_millis(30));
    player.seek(Seconds(mid(20)));
    player.step_to(Seconds(mid(21)));
    player.seek_by(Seconds(0.48));
    let to = player.seeking_to().expect("a step waiting");
    assert!((to - mid(33)).abs() < 1e-9, "{to}");
    let shown = shown_till_landed(&mut player);
    let at = player.position();
    assert!((at - mid(33)).abs() < 1e-9, "at {at}, shown {shown:?}");
    assert_eq!(shown.last(), Some(&33));
    assert!(
        shown.contains(&21),
        "the step's frame showed first: {shown:?}"
    );
}

#[test]
fn skips_pressed_while_steps_go_on_without_a_seek_wait_for_each_frame() {
    // No B-frames, each frame 30 ms after the one before: both steps go
    // on to one still decoding.
    let fixture = crate::testing::fixture("clip-one-key.mp4");
    let mut player = Player::open(Source::File(fixture), None, stepped(false, false));
    assert_eq!(shown_till_landed(&mut player), [0]);
    player.slow_decoding(Duration::from_millis(30));
    player.seek(Seconds(mid(20)));
    assert_eq!(shown_till_landed(&mut player).last(), Some(&20));
    player.step_to(Seconds(mid(21)));
    player.step_to(Seconds(mid(22)));
    player.seek_by(Seconds(0.48));
    let to = player.seeking_to().expect("a step waiting");
    assert!((to - mid(34)).abs() < 1e-9, "{to}");
    let shown = shown_till_landed(&mut player);
    assert_eq!(shown, [20, 21, 22, 34]);
}

#[test]
fn skips_waiting_go_no_further_than_the_start_or_the_end() {
    let fixture = crate::testing::fixture("clip.mp4");
    let mut player = Player::open(Source::File(fixture), None, stepped(false, false));
    assert_eq!(shown_till_landed(&mut player), [0]);
    player.slow_decoding(Duration::from_millis(5));
    player.seek(Seconds(mid(30)));
    player.seek_by(Seconds(-5.0));
    assert_eq!(player.seeking_to(), Some(0.0));
    player.seek_by(Seconds(10.0));
    assert_eq!(player.seeking_to(), player.duration());
    shown_till_landed(&mut player);
    assert_eq!(Some(player.position()), player.duration());
}

#[test]
fn skips_back_as_far_as_on_while_a_seek_is_on_its_way_stay_there() {
    // Its one keyframe more than a skip's reach behind, where a skip back
    // lands; playing, it keeps no frames to land on instead.
    let fixture = crate::testing::fixture("clip-one-key.mp4");
    let mut player = Player::open(Source::File(fixture), None, stepped(true, false));
    playing(&mut player);
    player.slow_decoding(Duration::from_millis(5));
    // Back first, adding up to a hair behind, as floats do.
    let skips: [&[f64]; 2] = [&[-0.1, -0.1, -0.1, 0.1, 0.1, 0.1], &[0.5, -0.5]];
    for skips in skips {
        player.seek(Seconds(mid(40)));
        for &by in skips {
            player.seek_by(Seconds(by));
        }
        shown_till_landed(&mut player);
        let at = player.position();
        let from = mid(40) - 1e-9;
        assert!(
            (from..mid(40) + 0.5).contains(&at),
            "at {at} after {skips:?}"
        );
    }
}

/// Tick `player`, set to play, till it plays.
#[track_caller]
fn playing(player: &mut Player) {
    ticked_till(player, |player| {
        (player.is_playing() && !player.is_buffering()) || player.error().is_some()
    });
    assert_eq!(player.error(), None);
}

/// Whether skips wait at a tick after the seek before them showed its
/// frame, before they go.
fn skips_wait_landed(player: &Player) -> bool {
    player.seeking_to().is_some() && !player.is_seeking()
}

#[test]
fn while_skips_wait_a_playing_player_waits_and_plays_on_once_they_stop() {
    let fixture = crate::testing::fixture("clip-one-key.mp4");
    let mut player = Player::open(Source::File(fixture), None, stepped(true, false));
    playing(&mut player);
    player.slow_decoding(Duration::from_millis(5));
    let mut landed = 0;
    held_checking(
        &mut player,
        0.125,
        20,
        Duration::from_millis(20),
        |player| {
            if skips_wait_landed(player) {
                landed += 1;
                assert!(player.is_buffering(), "it plays between skips");
            }
        },
    );
    assert!(landed >= 1, "no skip waited for one that landed");
    assert!(player.is_playing());
    let at = player.position();
    assert!(
        (2.5..3.0).contains(&at),
        "from where they add up to: at {at}"
    );
}

#[test]
fn while_skips_wait_it_prefetches_nothing_and_once_they_land_around_there() {
    let fixture = crate::testing::fixture("clip-one-key.mp4");
    // Playing, it keeps no frames and prefetches none; paused, the first
    // skip goes before a tick could start it.
    let options = PlayerOptions {
        autoplay: true,
        ..prefetching()
    };
    let mut player = Player::open(Source::File(fixture), None, options);
    playing(&mut player);
    player.slow_decoding(Duration::from_millis(5));
    player.pause();
    let from = player.position();
    let mut landed = 0;
    // Each skip decoding from its one keyframe, at 0.
    held_checking(&mut player, 0.25, 10, Duration::from_millis(30), |player| {
        if skips_wait_landed(player) {
            landed += 1;
            let wanted = player.kept.prefetch.as_ref().and_then(Prefetch::wanted);
            assert!(wanted.is_none(), "it prefetched around a skip's landing");
        }
    });
    assert!(landed >= 1, "no skip waited for one that landed");
    player.tick();
    let wanted = player.kept.prefetch.as_ref().and_then(Prefetch::wanted);
    let around = wanted.map(|around| around.time).expect("it prefetches");
    assert!(
        (around - from - 2.5).abs() < 1e-9,
        "around {around}, from {from}"
    );
}

#[test]
fn paused_a_seek_to_its_end_shows_its_last_frame() {
    // 50 frames, the last from 1.96 s to its end at 2 s.
    let fixture = crate::testing::fixture("clip.mp4");
    let mut player = Player::open(Source::File(fixture), None, stepped(false, false));
    assert_eq!(shown_till_landed(&mut player), [0]);
    let end = player.duration().unwrap();
    assert_eq!(end, 2.0);
    for to in [end, 1.99, 1.97, end + 1.0] {
        player.seek(Seconds(0.5));
        shown_till_landed(&mut player);
        player.seek(Seconds(to));
        let shown = shown_till_landed(&mut player);
        assert_eq!(shown.last(), Some(&49), "sought to {to}: {shown:?}");
        assert_eq!(player.position(), to.min(end));
    }
}

/// A paused seek to its end waits for the frame it shows there, however
/// late it's queued: queued, and its picture said to end, once a tick
/// took the frames due, as a busy machine can, it's still waited for,
/// the frame before it shown, and shows at the next tick.
#[test]
fn a_paused_seek_to_its_end_waits_for_its_frame_queued_as_a_tick_takes_the_frames_due() {
    let fixture = crate::testing::fixture("clip.mp4");
    let mut player = Player::open(Source::File(fixture), None, stepped(false, false));
    assert_eq!(shown_till_landed(&mut player), [0]);
    player.seek(Seconds(0.5));
    shown_till_landed(&mut player);
    assert_eq!(frame_number(&player), Some(12));
    let read = Arc::new(Gate::default());
    player.shared().hold_reading(1, Arc::clone(&read));
    player.seek(Seconds(2.0));
    read.wait_reached(1);
    player.after_taking_frames(move |shared| {
        read.open();
        until(|| shared.video_ended());
    });
    player.tick();
    assert_eq!(frame_number(&player), Some(12));
    assert!(player.is_buffering(), "landed on the frame before");
    player.tick();
    assert_eq!(frame_number(&player), Some(49));
    assert!(!player.is_buffering());
    assert_eq!(player.seeking_to(), None);
    assert_eq!(player.position(), 2.0);
}

/// A paused step on to its last frame waits for that frame, however late
/// it's queued: queued, and its picture said to end, once a tick took the
/// frames due, as a busy machine can, the step is still on its way, a
/// frame before it shown, and it shows at the next tick.
#[test]
fn a_paused_step_on_to_its_last_frame_waits_for_it_queued_as_a_tick_takes_the_frames_due() {
    let fixture = crate::testing::fixture("clip.mp4");
    let mut player = Player::open(Source::File(fixture), None, stepped(false, false));
    assert_eq!(shown_till_landed(&mut player), [0]);
    // Each packet of its picture takes its time, which the test steps only
    // till it lands at frame 40: its decoder is then short of the last.
    player.slow_decoding(2 * TAKING_STEP);
    player.seek(Seconds(mid(40)));
    ticked_till(&mut player, |player| {
        !player.is_buffering() && frame_number(player) == Some(40)
    });
    assert!(!player.shared().video_ended());
    // Woken by the step, it takes its time over a packet short of the end.
    player.step_to(Seconds(mid(49)));
    until(|| player.shared().taking());
    player.after_taking_frames(|shared| {
        shared.slow_decoding(Duration::ZERO);
        shared.time().step(2 * TAKING_STEP);
        until(|| shared.video_ended());
    });
    player.tick();
    let shown = frame_number(&player).expect("a frame");
    assert!((40..49).contains(&shown), "frame {shown}");
    assert!(player.seeking_to().is_some(), "landed on frame {shown}");
    player.tick();
    assert_eq!(frame_number(&player), Some(49));
    assert_eq!(player.seeking_to(), None);
}
#[test]
fn paused_a_seek_past_where_its_picture_ends_shows_its_last_frame() {
    // Its picture ends at 2 s, its sound and subtitles at 2.021 s.
    for sound in [false, true] {
        let fixture = crate::testing::fixture("clip-languages.mkv");
        let mixer = sound.then(|| Mixer::patient(48_000));
        let mut player = Player::open(Source::File(fixture), mixer, stepped(false, false));
        assert_eq!(shown_till_landed(&mut player), [0]);
        let end = player.duration().unwrap();
        assert!(end > 2.01, "{end}");
        for to in [end, 2.01] {
            player.seek(Seconds(0.5));
            shown_till_landed(&mut player);
            player.seek(Seconds(to));
            let shown = shown_till_landed(&mut player);
            assert_eq!(
                shown.last(),
                Some(&49),
                "sound {sound}, sought to {to}: {shown:?}"
            );
            assert_eq!(player.position(), to);
        }
    }
}

#[test]
fn a_scrub_to_its_end_shows_its_last_frame() {
    let fixture = crate::testing::fixture("clip.mp4");
    let mut player = Player::open(Source::File(fixture), None, stepped(false, false));
    assert_eq!(shown_till_landed(&mut player), [0]);
    let end = player.duration().unwrap();
    player.scrub(Seconds(end));
    ticked_till(&mut player, |player| {
        frame_number(player) == Some(49) || player.error().is_some()
    });
    assert_eq!(player.error(), None);
    assert_eq!(player.position(), end);
}

#[test]
fn playing_a_seek_to_its_end_plays_it_out() {
    let fixture = crate::testing::fixture("clip.mp4");
    let mixer = Mixer::patient(48_000);
    let mut player = Player::open(
        Source::File(fixture),
        Some(mixer.clone()),
        stepped(true, false),
    );
    playing(&mut player);
    let end = player.duration().unwrap();
    player.seek(Seconds(end));
    let played_out = play_on(&mut player, Some(&mixer), STEP, |player, _| {
        player.has_played_out()
    });
    assert!(played_out, "{:?}", player.error());
    assert_eq!(player.position(), end);
}

#[test]
fn a_sound_only_file_sought_to_its_end_is_there_paused_and_plays_out_playing() {
    let fixture = crate::testing::fixture("tone.m4a");
    let mixer = Mixer::patient(48_000);
    let mut player = Player::open(
        Source::File(fixture),
        Some(mixer.clone()),
        stepped(false, false),
    );
    ticked_till(&mut player, |player| !player.is_buffering());
    let end = player.duration().unwrap();
    player.seek(Seconds(end));
    ticked_till(&mut player, |player| {
        !player.is_buffering() && player.seeking_to().is_none()
    });
    assert_eq!(player.position(), end);
    assert_eq!((player.frame_pts(), player.error()), (None, None));
    assert!(!player.has_played_out());
    player.seek(Seconds(0.2));
    player.play();
    let played = play_on(&mut player, Some(&mixer), STEP, |player, _| {
        player.is_playing() && player.position() > 0.3
    });
    assert!(played, "{:?}", player.error());
    player.seek(Seconds(end));
    let played_out = play_on(&mut player, Some(&mixer), STEP, |player, _| {
        player.has_played_out()
    });
    assert!(played_out, "{:?}", player.error());
    assert_eq!(player.position(), end);
}

#[test]
fn paused_a_seek_to_the_end_past_where_its_frames_are_damaged_shows_none_before_that() {
    // Its frames from 1.5 s on written over, those before decoding.
    let path = crate::testing::made::damaged("clip.mp4", 1.5);
    let mut player = Player::open(Source::File(path.clone()), None, stepped(false, false));
    assert_eq!(shown_till_landed(&mut player), [0]);
    player.seek(Seconds(0.5));
    assert_eq!(shown_till_landed(&mut player).last(), Some(&12));
    let end = player.duration().unwrap();
    player.seek(Seconds(end));
    assert_eq!(shown_till_landed(&mut player), [12]);
    assert_eq!(player.position(), end);
    player.seek(Seconds(1.22));
    assert_eq!(shown_till_landed(&mut player).last(), Some(&30));
    std::fs::remove_file(path).unwrap();
}

/// The frames `player` shows, by number, playing on a millisecond of its
/// time at a time (`play_on`) till it's played out or `till` says to
/// stop, each with where its clock was as it showed.
fn shown_playing(player: &mut Player, till: impl Fn(i64) -> bool) -> Vec<(i64, f64)> {
    let mut shown: Vec<(i64, f64)> = Vec::new();
    let stopped = play_on(player, None, TAKING_STEP, |player, _| {
        if let Some(frame) = frame_number(player)
            && shown.last().is_none_or(|&(last, _)| last != frame)
        {
            shown.push((frame, player.position()));
        }
        player.has_played_out() || shown.last().is_some_and(|&(frame, _)| till(frame))
    });
    assert!(stopped, "played on: {shown:?}");
    shown
}

#[test]
fn played_at_4x_the_frame_shown_is_the_one_due_by_the_clock() {
    // 6 s at 25 fps, played on the clock alone.
    let fixture = crate::testing::fixture("clip-one-key.mp4");
    let mut player = Player::open(Source::File(fixture), None, stepped(false, false));
    assert_eq!(shown_till_landed(&mut player), [0]);
    player.set_speed(4.0);
    player.play();
    let at_2 = play_on(&mut player, None, TAKING_STEP, |player, _| {
        player.position() >= 2.0
    });
    assert!(at_2, "{:?}", player.error());
    // Each tick a millisecond of its time apart, 4 ms of the clip, once
    // the frame due is decoded: the frame shown is the last due, a frame's
    // time back at most.
    let mut off = Vec::new();
    play_on(&mut player, None, TAKING_STEP, |player, _| {
        let shown = player.frame_pts().unwrap();
        off.push(player.position() - shown);
        player.position() >= 5.0
    });
    assert_eq!(off.len(), 751, "3 s of the clip in 750 steps");
    let within = (off.iter()).filter(|&&off| (-1e-9..0.04).contains(&off));
    assert_eq!(within.count(), off.len(), "{off:?}");
}

#[test]
fn played_at_1x_decoding_slower_than_it_plays_every_frame_shows_late() {
    // Decoded at about 17 frames a second, slower than its 25, from the
    // start, on a time the test steps a frame's time at a time.
    let fixture = crate::testing::fixture("clip.mp4");
    let (options, time) = stepped_options(true, false);
    let mut player = Player::open(Source::File(fixture), None, options);
    player.slow_decoding(Duration::from_millis(60));
    let mut shown = Vec::new();
    play_until(&mut player, &time, Duration::from_millis(40), |player| {
        if let Some(frame) = frame_number(player)
            && shown.last() != Some(&frame)
        {
            shown.push(frame);
        }
        shown.last().is_some_and(|&frame| frame >= 26)
    });
    assert_eq!(shown, (0..=26).collect::<Vec<_>>());
}

#[test]
fn played_at_2x_decoding_faster_than_it_plays_every_frame_shows() {
    let fixture = crate::testing::fixture("clip.mp4");
    let mut player = Player::open(Source::File(fixture), None, stepped(false, false));
    assert_eq!(shown_till_landed(&mut player), [0]);
    player.set_speed(2.0);
    player.play();
    let shown = shown_playing(&mut player, |_| false);
    let frames: Vec<i64> = shown.iter().map(|&(frame, _)| frame).collect();
    assert_eq!(frames, (0..50).collect::<Vec<_>>(), "{shown:?}");
}

#[test]
fn played_at_4x_faster_than_it_decodes_the_picture_keeps_up_going_on_from_a_keyframe() {
    // 2 s at 25 fps, its keyframes at 0 and 1 s, frames 0 and 25, decoded
    // at 50 frames a second of its time, half as fast as 4x shows them:
    // played from the start, none decoded paused around it beforehand.
    let fixture = crate::testing::fixture("clip.mp4");
    let (options, time) = stepped_options(true, false);
    let mut player = Player::open(Source::File(fixture), None, options);
    player.slow_decoding(Duration::from_millis(20));
    player.set_speed(4.0);
    let mut shown: Vec<(i64, f64)> = Vec::new();
    let stopped = play_until(&mut player, &time, TAKING_STEP, |player| {
        if let Some(frame) = frame_number(player)
            && shown.last().is_none_or(|&(last, _)| last != frame)
        {
            shown.push((frame, player.position()));
        }
        player.has_played_out() || shown.last().is_some_and(|&(frame, _)| frame >= 30)
    });
    assert!(stopped, "played on: {shown:?}");
    let frames: Vec<i64> = shown.iter().map(|&(frame, _)| frame).collect();
    assert!(frames.is_sorted(), "{shown:?}");
    // The frames before the keyframe due as they decode are passed over,
    // and it shows a little after it's due, not far behind.
    let at = shown.iter().find(|&&(frame, _)| frame == 25);
    assert!(at.is_some_and(|&(_, clock)| clock < 1.5), "{shown:?}");
    let before = frames
        .iter()
        .filter(|&&frame| (1..25).contains(&frame))
        .count();
    assert!(before < 20, "{shown:?}");
}

/// A tick that changes nothing it tells its cache takes the cache's lock
/// no more, nor its prefetch's: paused, keeping its frames, or playing on
/// a cache of its own, keeping none. One that does, as it plays or
/// pauses, tells it.
#[test]
fn a_tick_that_changes_nothing_it_tells_its_cache_doesnt_lock_it() {
    for autoplay in [false, true] {
        let clip = crate::testing::fixture("clip.mp4");
        let options = PlayerOptions {
            prefetch: true,
            ..stepped(autoplay, false)
        };
        let mut player = Player::open(Source::File(clip), None, options);
        shown_till_landed(&mut player);
        let cache = joined(&mut player);
        let taker = player.joined.taker;
        let keeps = |cache: &FrameCache| cache.taker(taker).is_some();
        assert_eq!(keeps(&cache), !autoplay, "playing: {autoplay}");
        player.tick();
        assert_eq!(
            player.kept.prefetch.is_some(),
            !autoplay,
            "playing: {autoplay}"
        );
        let locks = (frame_cache::hooks::locks_here(), Prefetch::wants_here());
        for _ in 0..3 {
            player.tick();
        }
        let now = (frame_cache::hooks::locks_here(), Prefetch::wants_here());
        assert_eq!(now, locks, "playing: {autoplay}");
        if autoplay {
            player.pause();
        } else {
            player.play();
        }
        player.tick();
        assert_eq!(keeps(&cache), autoplay, "then playing: {}", !autoplay);
        let then = (frame_cache::hooks::locks_here(), Prefetch::wants_here());
        assert!(then.0 > now.0, "then playing: {}", !autoplay);
        assert!(then.1 > now.1, "then playing: {}", !autoplay);
    }
}

/// Kept awake, as while its block casts, or where waking would be slow, it
/// never rests: the frames kept go all the same once it's been paused with
/// nothing to do as long as resting and then those going would take. Its
/// next tick has its cache take them again.
#[test]
fn kept_awake_its_frames_kept_go_once_paused_as_long_as_resting_would_take() {
    let mixer = Mixer::patient(48_000);
    let path = crate::testing::fixture("clip.mp4");
    let mut player = Player::open(Source::File(path), Some(mixer), stepped(false, false));
    let pictures = Duration::from_millis(300);
    player.shared.rest_after(REST, pictures);
    player.stay_awake(true);
    shown_till_landed(&mut player);
    player.seek(Seconds(1.5));
    shown_till_landed(&mut player);
    let cache = player.frame_cache().clone();
    assert!(!cache.is_empty(), "kept while paused");
    assert!(!rests_after(&mut player, REST + pictures - STEP), "rested");
    assert!(!cache.is_empty(), "let go of early");
    assert!(!rests_after(&mut player, STEP), "rested");
    assert!(cache.is_empty(), "{} kept", cache.len());
    player.tick();
    assert_eq!(cache.taker(player.joined.taker), Some(None), "taken");
    // Paused that long again, with nothing kept since, they go once.
    assert!(!rests_after(&mut player, REST + pictures));
    player.seek(Seconds(0.5));
    shown_till_landed(&mut player);
    assert!(!cache.is_empty(), "kept after a seek");
}

/// Over the budget all caches keep together, the cache of the player
/// drawn latest keeps its frames, and that of one drawn before lets them
/// go. That one keeps them again once it seeks, drawn latest then.
#[test]
fn over_the_budget_the_cache_of_the_player_drawn_latest_keeps_its_frames() {
    frame_cache::hooks::set_budget(frame_cache::CACHE_BYTES);
    let clip = crate::testing::fixture("clip.mp4");
    let other = made::in_own_folder(&clip, "drawn-later", &[] as &[(&str, &[u8])]);
    let mut early = Player::open(Source::File(clip), None, stepped(false, false));
    let early_cache = joined(&mut early);
    shown_till_landed(&mut early);
    assert!(!early_cache.is_empty(), "kept alone");
    // Joined, the cache of a player not drawn yet has none of the budget:
    // what's decoded before it's drawn isn't kept. Its decode thread is
    // held, before it reads a packet, till it's drawn.
    let known = Arc::new(Gate::default());
    (crate::decoder::HELD_KNOWN.lock().unwrap()).push((other.clone(), known.clone()));
    let mut late = Player::open(Source::File(other), None, stepped(false, false));
    known.wait_reached(1);
    let late_cache = joined(&mut late);
    known.open();
    shown_till_landed(&mut late);
    frame_cache::hooks::share(&mut late);
    assert!(!Arc::ptr_eq(&early_cache, &late_cache), "another file's");
    assert_eq!(late_cache.usage().1, frame_cache::CACHE_BYTES);
    assert!(!late_cache.is_empty(), "kept");
    assert_eq!(early_cache.usage(), (0, 0), "drawn before");
    early.seek(Seconds(1.0));
    shown_till_landed(&mut early);
    frame_cache::hooks::share(&mut early);
    assert_eq!(early_cache.usage().1, frame_cache::CACHE_BYTES);
    early.seek(Seconds(0.5));
    shown_till_landed(&mut early);
    assert!(!early_cache.is_empty(), "kept after its seek");
    assert_eq!(late_cache.usage(), (0, 0), "drawn before then");
}

/// Its search for the files beside its file is work its time waits for:
/// what's due is had only once the search is done, as the subtitles it
/// opens with are picked without them once its time moves on far enough.
/// A test that holds the search at a gate, as on a share that doesn't
/// answer, has it go on when it wants: what's due is had meanwhile.
#[test]
fn what_is_due_waits_for_its_search_for_the_files_beside_it_unless_a_test_holds_it() {
    let srt = fs::read(crate::testing::fixture("clip.srt")).unwrap();
    let path = made::in_own_folder(
        &crate::testing::fixture("clip.mp4"),
        "due-after-search",
        &[("clip.srt", &srt), ("clip.en.srt", &srt)],
    );
    // One file on a share a test holds, another on a disk slow to answer.
    let held = crate::testing::held_open(path.with_file_name("clip.srt"));
    let slow = Arc::new(Gate::working());
    let slow_file = path.with_file_name("clip.en.srt");
    (crate::external::hooks::HELD.lock().unwrap()).push((slow_file, slow.clone()));
    let mut player = Player::open(Source::File(path), None, stepped(false, false));
    held.wait_reached(1);
    slow.wait_reached(1);
    caught_up(&mut player, STEP);
    held.open();
    player.tick();
    assert!(!player.has_what_is_due(STEP), "while it looks on");
    slow.open();
    caught_up(&mut player, STEP);
    assert!(player.shared.looked_for_files());
}

/// A player whose source isn't opened says why, and does nothing else: played,
/// it asks to be drawn, for its owner to open the source in another.
#[test]
fn a_player_not_to_open_its_source_says_why_and_never_does() {
    let source = Source::File(crate::testing::fixture("clip.mp4"));
    let why = "not now".to_owned();
    let options = PlayerOptions {
        prefetch: true,
        previews: true,
        ..stepped(true, false)
    };
    let mut player = Player::unopened(source.clone(), None, options, why.clone());
    assert_eq!(player.source(), &source);
    assert_eq!(player.error(), Some(why.clone()));
    assert!(!player.is_known());
    assert!(!player.is_playing() && !player.is_changing());
    assert!(player.preview.is_none(), "it reads the source too");
    assert!(!player.tick().animate);

    player.pause();
    assert!(!player.failed_playing());
    player.play();
    assert!(player.failed_playing(), "for its owner to see");
    assert_eq!(player.error(), Some(why));

    // Opened after all, by another player.
    let mut opened = Player::open(source, None, stepped(false, false));
    ticked_till(&mut opened, |player| player.is_known());
    assert_eq!(opened.error(), None);
}

/// A tone, two seconds of silence, and the tone again, with a picture as long.
fn with_a_pause() -> PathBuf {
    let picture = halves("160x120", "25", "4");
    let sound = "sine=frequency=440:sample_rate=48000:duration=4,\
                 volume=0:enable='between(t,1,3)'";
    let args = ["-f", "lavfi", "-i", &picture, "-f", "lavfi", "-i", sound];
    let how = ["-c:v", "libx264", "-c:a", "flac", "-g", "25"];
    made::media("kinds/pause.mkv", &[&args[..], &how].concat())
}

/// Plays the file of `with_a_pause` from `from` seconds at `speed` to its end,
/// and says where the picture was after each step, and for how many seconds the
/// tone was heard.
fn played_with_a_pause(skip_silence: bool, from: f64, speed: f64) -> (Vec<f64>, f64) {
    let mixer = Mixer::patient(48_000);
    let effects = Effects {
        skip_silence,
        ..Effects::default()
    };
    let options = PlayerOptions {
        effects,
        ..stepped(true, false)
    };
    let source = Source::File(with_a_pause());
    let mut player = Player::open(source, Some(mixer.clone()), options);
    player.set_speed(speed);
    if from > 0.0 {
        player.seek(Seconds(from));
    }
    let (mut steps, mut sounded) = (Vec::new(), 0);
    assert!(play_on(&mut player, Some(&mixer), STEP, |player, sound| {
        steps.extend(player.frame_pts());
        sounded += sound.iter().filter(|frame| frame[0].abs() > 0.01).count();
        player.has_played_out()
    }));
    assert_eq!(player.speed(), speed, "its own speed is as it was");
    (steps, sounded as f64 / 48_000.0)
}

/// A pause is over sooner, picture and sound, and what is around it plays as
/// long as it did.
#[test]
fn a_pause_in_the_sound_plays_faster_with_its_picture() {
    for (skip_silence, took) in [(false, 4.0), (true, 4.0 - 1.7 * 0.75)] {
        let (steps, sounded) = played_with_a_pause(skip_silence, 0.0, 1.0);
        let is = steps.len() as f64 * STEP.as_secs_f64();
        assert!((is - took).abs() < 0.15, "{is} s, not {took}");
        assert!((1.8..2.1).contains(&sounded), "{sounded} s of the tone");
        let shows = |from: f64, to: f64| {
            let steps = steps.iter().filter(|&&pts| pts >= from && pts < to);
            steps.count() as f64 * STEP.as_secs_f64()
        };
        let in_pause = shows(1.4, 2.6);
        let want = if skip_silence { 0.3 } else { 1.2 };
        assert!((in_pause - want).abs() < 0.06, "{in_pause} s of the pause");
        assert!((shows(0.0, 1.0) - 1.0).abs() < 0.1);
        assert!((shows(3.0, 4.0) - 1.0).abs() < 0.15);
    }
}

/// From the middle of the pause on, what is left of it is one too. At twice the
/// speed, the pause plays no faster than at the usual one.
#[test]
fn a_pause_is_skipped_after_a_seek_into_it_and_at_another_speed() {
    let left = 2.0 - 0.7 * 0.75;
    let fast = (4.0 - 1.7) / 2.0 + 1.7 / 4.0;
    for (from, speed, took) in [(2.0, 1.0, left), (0.0, 2.0, fast)] {
        let (steps, _) = played_with_a_pause(true, from, speed);
        let is = steps.len() as f64 * STEP.as_secs_f64();
        assert!((is - took).abs() < 0.15, "{is} s, not {took}");
    }
}
