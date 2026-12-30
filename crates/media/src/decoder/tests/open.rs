use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use super::open_input;
use crate::certificates::Certificates;
use crate::clock::Time;
use crate::external;
use crate::picking::Wanted;
use crate::player::{Player, PlayerOptions};
use crate::source::Source;
use crate::testing::held_open;
use crate::testing::made::in_own_folder;
use crate::testing::{Gate, changed, stream_media, test_folder, until};
use crate::tests::{play_until, stepped_options, subtitle_text, video_with_subtitle_files};
use crate::time::Seconds;
use crate::tracks::TrackKind;

#[test]
fn closed_while_looking_for_subtitle_files_it_waits_for_them_no_longer() {
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc::sync_channel;

    // A search that never ends, as on a share that's stopped answering.
    let (_searching, looking) = sync_channel::<Vec<u8>>(1);
    let stopped = AtomicBool::new(false);
    // How many times it's looked whether it's closed.
    let looks = AtomicUsize::new(0);
    let closed = || {
        looks.fetch_add(1, Ordering::SeqCst);
        changed();
        stopped.load(Ordering::SeqCst)
    };
    thread::scope(|scope| {
        let waiting = scope.spawn(move || super::found(&looking, closed));
        until(|| looks.load(Ordering::SeqCst) >= 2);
        assert!(!waiting.is_finished(), "it waits while it's open");
        stopped.store(true, Ordering::SeqCst);
        let at = looks.load(Ordering::SeqCst);
        assert!(waiting.join().unwrap().is_err());
        // Given up the next time it looked.
        let looked = looks.load(Ordering::SeqCst);
        assert!(looked <= at + 1, "{looked} looks, closed at {at}");
    });
    // What's found comes, and a search that failed finds nothing.
    let (searching, looking) = sync_channel(1);
    searching.send(vec![1]).unwrap();
    assert_eq!(super::found(&looking, || true).unwrap(), Some(vec![1]));
    drop(searching);
    assert_eq!(super::found(&looking, || false).unwrap(), None);
}

#[test]
fn a_playlist_on_disk_reaches_no_network() {
    ffmpeg_next::init().unwrap();
    // Each connection counted and cut off, so one fails rather than waits.
    let listening = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listening.local_addr().unwrap().port();
    let connected = Arc::new(AtomicUsize::new(0));
    let counting = Arc::clone(&connected);
    thread::spawn(move || {
        for stream in listening.incoming() {
            counting.fetch_add(1, Ordering::SeqCst);
            drop(stream);
        }
    });
    let folder = std::env::temp_dir().join(format!("plays-network-{}", std::process::id()));
    let folder = crate::testing::remove_after_test(folder);
    fs::create_dir_all(&folder).unwrap();
    let list = folder.join("list.m3u8");
    let segment = format!("http://127.0.0.1:{port}/segment.ts");
    fs::write(
        &list,
        format!("#EXTM3U\n#EXT-X-TARGETDURATION:10\n#EXTINF:10,\n{segment}\n#EXT-X-ENDLIST\n"),
    )
    .unwrap();
    let refused = open_input(&Source::File(list), &Certificates::default(), None, || {
        false
    })
    .map(|_| ());
    let why = format!("{:#}", refused.unwrap_err());
    assert!(why.contains("which Plays does not reach from it"), "{why}");
    assert_eq!(connected.load(Ordering::SeqCst), 0);
}

#[test]
fn a_live_stream_read_but_not_played_opens_at_its_edge_wherever_it_asks_to_start() {
    ffmpeg_next::init().unwrap();
    let list = stream_media().join("hls/live.m3u8");
    let text = fs::read_to_string(&list).unwrap();
    let asking = text.replacen("#EXTM3U\n", "#EXTM3U\n#EXT-X-START:TIME-OFFSET=0\n", 1);
    assert_ne!(asking, text);
    let folder = test_folder("open-start");
    fs::create_dir_all(&folder).unwrap();
    for n in 0..4 {
        let segment = format!("segment{n}.ts");
        fs::copy(list.with_file_name(&segment), folder.join(&segment)).unwrap();
    }
    let asks = folder.join("asks.m3u8");
    fs::write(&asks, asking).unwrap();
    let [first, asked] = [list, asks].map(|list| {
        let mut input = open_input(&Source::File(list), &Certificates::default(), None, || {
            false
        })
        .unwrap();
        input.packets().next().unwrap().1.dts()
    });
    assert_eq!(asked, first);
}

/// As Linux may have one: macOS's own disks refuse a name that isn't
/// UTF-8.
#[cfg(target_os = "linux")]
#[test]
fn a_video_whose_name_isnt_utf8_plays() {
    use std::os::unix::ffi::OsStrExt as _;
    let folder = crate::testing::test_folder("odd-name-plays");
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join(std::ffi::OsStr::from_bytes(b"clip\xff.mp4"));
    fs::copy(crate::testing::fixture("clip.mp4"), &path).unwrap();
    let (mut player, time) = first_frame(&path, Wanted::default(), true);
    let frame = Duration::from_millis(40);
    assert!(play_until(&mut player, &time, frame, |player| {
        player.frame_pts().is_some_and(|pts| pts > 0.5)
    }));
    assert!(player.error().is_none(), "{:?}", player.error());
}

/// An HLS playlist on disk, and its segments, in a folder so named too.
#[cfg(target_os = "linux")]
#[test]
fn a_playlist_whose_name_isnt_utf8_plays_the_segments_beside_it() {
    use std::os::unix::ffi::OsStrExt as _;
    let folder = crate::testing::test_folder("odd-name-playlist");
    let folder = folder.join(std::ffi::OsStr::from_bytes(b"films\xff"));
    fs::create_dir_all(&folder).unwrap();
    let made = crate::testing::stream_media().join("hls");
    for entry in fs::read_dir(&made).unwrap().flatten() {
        fs::copy(entry.path(), folder.join(entry.file_name())).unwrap();
    }
    let list = folder.join(std::ffi::OsStr::from_bytes(b"vod\xff.m3u8"));
    fs::rename(folder.join("vod.m3u8"), &list).unwrap();
    let packets = |list: PathBuf| {
        let mut input = open_input(&Source::File(list), &Certificates::default(), None, || {
            false
        })
        .unwrap();
        input.packets().count()
    };
    let all = packets(made.join("vod.m3u8"));
    assert!(all > 0);
    assert_eq!(packets(list), all);
}

/// With a zero in it: the file named by what comes before isn't opened in
/// its place.
#[test]
fn a_path_no_file_can_have_is_an_error() {
    let mut cut = crate::testing::fixture("clip.mp4").into_os_string();
    cut.push("\0.mp4");
    let source = Source::File(cut.into());
    let refused = open_input(&source, &Certificates::default(), None, || false).map(|_| ());
    let why = format!("{:#}", refused.unwrap_err());
    assert!(
        why.starts_with(&format!("could not open {source}")),
        "{why}"
    );
}

/// A live HLS stream, as opened and once gone live again: each time it
/// waits on its server for what comes next, a seek gives the wait up and
/// lands at once, rather than once the server answers, which it never
/// does.
#[test]
fn a_seek_gives_up_a_live_streams_wait_for_its_server_once_gone_live_too() {
    use crate::Player;
    use crate::testing::{http, stream_media};
    use crate::tests::options;

    let made = stream_media().join("hls");
    let folder = crate::testing::test_folder("live-held");
    fs::create_dir_all(&folder).unwrap();
    let mut playlist =
        "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:0\n".to_owned();
    for n in 0..4 {
        let segment = format!("segment{n}.ts");
        fs::copy(made.join(&segment), folder.join(&segment)).unwrap();
        playlist.push_str(&format!("#EXTINF:1.0,\n{segment}\n"));
    }
    fs::write(folder.join("live.m3u8"), playlist).unwrap();
    let (addr, hold) = http::serve_holding(folder);
    let source = Source::parse_url(&format!("http://{addr}/live.m3u8")).unwrap();
    let mut player = Player::open(source, None, options(true, false));
    let landed = |player: &mut Player| {
        until(|| {
            player.tick();
            player.error().is_some() || (!player.is_buffering() && player.frame_pts().is_some())
        });
        assert!(player.error().is_none(), "{:?}", player.error());
        player.frame_pts().unwrap()
    };
    landed(&mut player);
    assert!(player.is_live());
    for gone_live in [false, true] {
        if gone_live {
            player.seek(Seconds(100.0));
            landed(&mut player);
        }
        hold.hold_next("/live.m3u8");
        // Waiting on its server.
        until(|| hold.held(Duration::ZERO));
        let given_up = player.shared().seeks_interrupting();
        player.seek(Seconds(-0.5));
        let back = landed(&mut player);
        assert!((back + 0.5).abs() < 0.1, "half a second back, not {back}");
        assert!(
            player.shared().seeks_interrupting() > given_up,
            "its wait given up for the seek, gone live {gone_live}"
        );
    }
}

/// Hold the subtitle files `names` beside `path` shut, as on a share slow
/// to answer: their gates, which the test opens.
fn shut_beside(path: &Path, names: &[&str]) -> Vec<Arc<Gate>> {
    (names.iter())
        .map(|name| held_open(path.with_file_name(name)))
        .collect()
}

/// Hold the subtitle file at `path` unread, once opened, till the test
/// opens the gate given.
fn held_unread(path: PathBuf) -> Arc<Gate> {
    let gate = Arc::new(Gate::default());
    (external::hooks::HELD_UNREAD.lock().unwrap()).push((path, gate.clone()));
    gate
}

/// `path` opened as `wanted` wants, on a time the test steps, paused
/// unless it `plays`, once it shows a frame; with the time.
fn first_frame(path: &Path, wanted: Wanted, plays: bool) -> (Player, Time) {
    let (options, time) = stepped_options(plays, false);
    let options = PlayerOptions { wanted, ..options };
    let mut player = Player::open(Source::File(path.to_path_buf()), None, options);
    until(|| {
        player.tick();
        player.error().is_some() || player.frame_pts().is_some()
    });
    assert!(player.error().is_none(), "{:?}", player.error());
    (player, time)
}

/// Wait for the subtitles `player` opens with to be picked.
fn settled(player: &mut Player) {
    until(|| {
        player.tick();
        player.subtitles_settled()
    });
}

/// Wait for `player` to show `text`.
fn showing(player: &mut Player, text: &[&str]) {
    until(|| {
        player.tick();
        subtitle_text(player) == text
    });
}

/// Wait for `player`, paused, to queue every frame it has room for, as
/// its decoder decodes nothing more once it has.
fn queued_all(player: &mut Player) {
    loop {
        let queued = player.queued().len();
        player.decoder_looked_again();
        if player.queued().len() == queued {
            return;
        }
    }
}

#[test]
fn it_plays_before_the_subtitle_files_beside_it_are_found_then_picks_from_them() {
    let files = [
        ("clip.en.srt", "Hello"),
        ("clip.fr.srt", "Bonjour"),
        ("clip.it.srt", "Ciao"),
    ];
    let path = video_with_subtitle_files("held-shut", &files);
    let shut = shut_beside(&path, &files.map(|(name, _)| name));
    // The one shown, held unread once opened.
    let english = held_unread(path.with_file_name("clip.en.srt"));

    // A frame, with none of the files opened yet.
    let (mut player, _) = first_frame(&path, Wanted::default(), false);
    assert!(!player.subtitles_settled(), "picked without the files");
    for gate in &shut {
        gate.open();
    }
    settled(&mut player);
    let info = player.info().unwrap();
    let subtitles: Vec<_> = info.tracks(TrackKind::Subtitle).collect();
    // Numbered after its own stream, its video, in turn.
    let numbers: Vec<_> = subtitles.iter().map(|track| track.index).collect();
    assert_eq!(numbers, [1, 2, 3]);
    // English, the first by name, as a file beside it is shown.
    assert_eq!(info.subtitle_track, Some(1));

    // Shown once it's read.
    english.wait_reached(1);
    player.seek(Seconds(1.0));
    until(|| {
        player.tick();
        player
            .frame_pts()
            .is_some_and(|pts| (pts - 1.0).abs() < 0.045)
    });
    assert_eq!(subtitle_text(&player), Vec::<String>::new(), "unread");
    english.open();
    showing(&mut player, &["Hello"]);
}

#[test]
fn a_share_that_never_answers_holds_up_neither_its_picture_nor_its_own_subtitles() {
    let video = crate::testing::fixture("clip-languages.mkv");
    let beside = [(
        "clip-languages.fr.srt",
        "1\n00:00:00,200 --> 00:00:01,000\nÀ côté\n",
    )];
    let path = in_own_folder(&video, "never-answers", &beside);
    let shut = shut_beside(&path, &[beside[0].0]);
    let french = Wanted {
        subtitle_languages: vec!["fre".to_owned()],
        ..Wanted::default()
    };

    let (mut player, time) = first_frame(&path, french, false);
    // Its search, on a thread of its own, comes to the share.
    shut[0].wait_reached(1);
    assert!(
        !player.subtitles_settled(),
        "picked before the file beside was waited for"
    );
    // Waited for as long as it waits.
    time.step(super::PICK_WAIT);
    settled(&mut player);
    // Its own French subtitles, the file beside it never found.
    let info = player.info().unwrap();
    assert_eq!(info.subtitle_track, Some(4));
    assert_eq!(info.tracks(TrackKind::Subtitle).count(), 2);
    player.seek(Seconds(0.5));
    showing(&mut player, &["Premier"]);

    // Closed, it goes, the search left to end alone: still held.
    drop(player);
    assert_eq!(shut[0].reached(), 1);
    shut[0].open();
}

/// Paused, with nothing to do but wait for a share to answer, its decoder
/// sleeps no longer than it waits for the files beside it, to pick its
/// own subtitles then. Once found, that's nothing to wake for.
#[test]
fn paused_while_a_share_holds_the_files_beside_it_its_decoder_wakes_to_pick() {
    let video = crate::testing::fixture("clip-languages.mkv");
    let beside = [(
        "clip-languages.fr.srt",
        "1\n00:00:00,200 --> 00:00:01,000\nÀ côté\n",
    )];
    let path = in_own_folder(&video, "paused-share-holds", &beside);
    let shut = shut_beside(&path, &[beside[0].0]);
    let (mut player, _) = first_frame(&path, Wanted::default(), false);
    // Resting long after.
    let rest = Duration::from_secs(600);
    player.rest_after(rest, rest);
    queued_all(&mut player);
    player.decoder_looked_again();
    let most = player.shared().sleeps_at_most();
    assert!(
        most.is_some_and(|most| most <= super::PICK_WAIT),
        "{most:?}, picking by {:?}",
        super::PICK_WAIT
    );

    shut[0].open();
    settled(&mut player);
    player.decoder_looked_again();
    let most = player.shared().sleeps_at_most();
    assert!(
        most.is_none_or(|most| most > super::PICK_WAIT),
        "{most:?}, found"
    );
}

#[test]
fn subtitles_picked_while_it_looks_for_the_files_beside_it_stay_picked() {
    let video = crate::testing::fixture("clip-languages.mkv");
    let beside = [(
        "clip-languages.fr.srt",
        "1\n00:00:00,200 --> 00:00:01,000\nÀ côté\n",
    )];
    let path = in_own_folder(&video, "picked-while-looking", &beside);
    let shut = shut_beside(&path, &[beside[0].0]);
    let french = Wanted {
        subtitle_languages: vec!["fre".to_owned()],
        ..Wanted::default()
    };

    let (mut player, _) = first_frame(&path, french, false);
    // Its own English ones, before the French file beside it, which it
    // would show, is found.
    player.select_track(TrackKind::Subtitle, Some(3));
    shut[0].open();
    settled(&mut player);
    let info = player.info().unwrap();
    assert_eq!(
        info.tracks(TrackKind::Subtitle).count(),
        3,
        "the file's listed"
    );
    assert_eq!(info.subtitle_track, Some(3));
    player.seek(Seconds(0.5));
    showing(&mut player, &["First"]);
}

#[test]
fn subtitles_turned_off_while_it_looks_for_the_files_beside_it_stay_off() {
    let video = crate::testing::fixture("clip-languages.mkv");
    let beside = [(
        "clip-languages.fr.srt",
        "1\n00:00:00,200 --> 00:00:01,000\nÀ côté\n",
    )];
    let path = in_own_folder(&video, "off-while-looking", &beside);
    let shut = shut_beside(&path, &[beside[0].0]);
    let french = Wanted {
        subtitle_languages: vec!["fre".to_owned()],
        ..Wanted::default()
    };

    let (mut player, _) = first_frame(&path, french, false);
    // None show yet: turned off as they are.
    assert_eq!(player.info().unwrap().subtitle_track, None);
    player.select_track(TrackKind::Subtitle, None);
    shut[0].open();
    settled(&mut player);
    let info = player.info().unwrap();
    assert_eq!(
        info.tracks(TrackKind::Subtitle).count(),
        3,
        "the file's listed"
    );
    assert_eq!(info.subtitle_track, None, "French shown after all");
}

#[test]
fn subtitles_turned_off_as_it_picks_from_the_files_beside_it_stay_off() {
    let video = crate::testing::fixture("clip-languages.mkv");
    let beside = [(
        "clip-languages.fr.srt",
        "1\n00:00:00,200 --> 00:00:01,000\nÀ côté\n",
    )];
    let path = in_own_folder(&video, "off-as-it-picks", &beside);
    let shut = shut_beside(&path, &[beside[0].0]);
    let french = Wanted {
        subtitle_languages: vec!["fre".to_owned()],
        ..Wanted::default()
    };

    let (mut player, time) = first_frame(&path, french, false);
    let listed = |player: &Player| player.info().unwrap().tracks(TrackKind::Subtitle).count();
    assert_eq!(listed(&player), 2, "the file beside it not found yet");
    let picking = Duration::from_secs(1);
    player.slow_picking(picking);
    shut[0].open();
    // Found, the French file beside it being picked.
    until(|| {
        player.tick();
        listed(&player) == 3
    });
    until(|| player.shared().taking());
    assert!(!player.subtitles_settled(), "being picked");
    player.select_track(TrackKind::Subtitle, None);
    time.step(picking);
    settled(&mut player);
    // Whatever it was to do since, done.
    player.decoder_looked_again();
    player.tick();
    assert_eq!(
        player.info().unwrap().subtitle_track,
        None,
        "French shown after all"
    );
}

#[test]
fn captions_found_before_the_files_beside_it_are_numbered_after_them() {
    let video = crate::testing::fixture("clip-eia608.mp4");
    let beside = [(
        "clip-eia608.en.srt",
        "1\n00:00:00,200 --> 00:00:01,000\nBeside\n",
    )];
    let path = in_own_folder(&video, "captions-after-files", &beside);
    let shut = shut_beside(&path, &[beside[0].0]);

    // Playing, as its video's packets carry them: two kinds, found in
    // the frames it queues before the file is.
    let (mut player, time) = first_frame(&path, Wanted::default(), true);
    let listed = |player: &Player| -> Vec<_> {
        (player.info().unwrap().tracks(TrackKind::Subtitle))
            .map(|track| (track.index, track.file.is_some()))
            .collect()
    };
    queued_all(&mut player);
    shut[0].open();
    let all = play_until(&mut player, &time, Duration::from_millis(40), |player| {
        listed(player).len() == 3
    });
    assert!(all, "listed {:?}", listed(&player));
    // Its video's stream, then the file, then the captions it carries.
    assert_eq!(listed(&player), [(1, true), (2, false), (3, false)]);
}

#[test]
fn captions_found_paused_before_the_files_beside_it_are_listed_once_they_are() {
    let video = crate::testing::fixture("clip-eia608.mp4");
    let beside = [(
        "clip-eia608.en.srt",
        "1\n00:00:00,200 --> 00:00:01,000\nBeside\n",
    )];
    let path = in_own_folder(&video, "captions-found-paused", &beside);
    let shut = shut_beside(&path, &[beside[0].0]);

    // Paused, it decodes only the frames it queues, which carry them.
    let (mut player, _) = first_frame(&path, Wanted::default(), false);
    queued_all(&mut player);
    shut[0].open();
    settled(&mut player);
    let listed = |player: &Player| -> Vec<_> {
        (player.info().unwrap().tracks(TrackKind::Subtitle))
            .map(|track| (track.index, track.file.is_some()))
            .collect()
    };
    until(|| {
        player.tick();
        listed(&player).len() > 1
    });
    assert_eq!(listed(&player)[..2], [(1, true), (2, false)]);
}
