use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use super::open_input;
use crate::files;
use crate::media::external;
use crate::media::picking::Wanted;
use crate::media::player::{Player, PlayerOptions};
use crate::media::source::Source;
use crate::media::tests::made::in_own_folder;
use crate::media::tests::{options, subtitle_text, video_with_subtitle_files, wait_until};
use crate::media::tracks::TrackKind;

#[test]
fn closed_while_looking_for_subtitle_files_it_waits_for_them_no_longer() {
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc::sync_channel;

    // A search that never ends, as on a share that's stopped answering.
    let (_searching, looking) = sync_channel::<Vec<u8>>(1);
    let stopped = AtomicBool::new(false);
    thread::scope(|scope| {
        let stopped = &stopped;
        let waiting = scope.spawn(move || {
            let began = Instant::now();
            (
                super::found(&looking, || stopped.load(Ordering::Relaxed)),
                began,
            )
        });
        thread::sleep(Duration::from_millis(200));
        assert!(!waiting.is_finished(), "it waits while it's open");
        stopped.store(true, Ordering::Relaxed);
        let (found, began) = waiting.join().unwrap();
        assert!(found.is_err());
        assert!(
            began.elapsed() < Duration::from_secs(1),
            "{:?}",
            began.elapsed()
        );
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
    let folder = files::gone_as_test_ends(folder);
    fs::create_dir_all(&folder).unwrap();
    let list = folder.join("list.m3u8");
    let segment = format!("http://127.0.0.1:{port}/segment.ts");
    fs::write(
        &list,
        format!("#EXTM3U\n#EXT-X-TARGETDURATION:10\n#EXTINF:10,\n{segment}\n#EXT-X-ENDLIST\n"),
    )
    .unwrap();
    assert!(open_input(&Source::File(list), None, || false).is_err());
    assert_eq!(connected.load(Ordering::SeqCst), 0);
}

/// A live HLS stream, as opened and once gone live again: each time it
/// waits on its server for what comes next, a seek gives the wait up and
/// lands at once, rather than once the server answers.
#[test]
fn a_seek_gives_up_a_live_streams_wait_for_its_server_once_gone_live_too() {
    use std::time::{Duration, Instant};

    use crate::media::Player;
    use crate::media::tests::{http, options, stream_media, wait_until};

    let made = stream_media().join("hls");
    let folder = files::test_folder("live-held");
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
        let landed = wait_until(Duration::from_secs(10), || {
            player.tick();
            !player.is_buffering() && player.frame_pts().is_some()
        });
        assert!(landed, "{:?}, at {:?}", player.error(), player.frame_pts());
        player.frame_pts().unwrap()
    };
    landed(&mut player);
    assert!(player.is_live());
    for gone_live in [false, true] {
        if gone_live {
            player.seek(100.0);
            landed(&mut player);
        }
        hold.next("/live.m3u8");
        assert!(
            hold.held(Duration::from_secs(10)),
            "it waits on its server, gone live {gone_live}"
        );
        let asked = Instant::now();
        player.seek(-0.5);
        let back = landed(&mut player);
        assert!((back + 0.5).abs() < 0.1, "half a second back, not {back}");
        assert!(
            asked.elapsed() < Duration::from_secs(3),
            "at once, gone live {gone_live}: {:?}",
            asked.elapsed()
        );
    }
}

/// Subtitle files beside a video that take `took` to open, as on a share
/// far away: `files`, with the text each shows from 0.5 s to 9.5 s.
fn slow_beside(test: &str, files: &[(&str, &str)], took: Duration) -> PathBuf {
    let path = video_with_subtitle_files(test, files);
    for (name, _) in files {
        let file = path.with_file_name(name);
        external::slow::TO_OPEN.lock().unwrap().push((file, took));
    }
    path
}

/// `path` opened as `wanted` wants, paused unless it `plays`, once it
/// shows a frame, which takes as long as it says.
fn first_frame(path: &Path, wanted: Wanted, plays: bool) -> (Player, Duration) {
    let start = Instant::now();
    let options = PlayerOptions {
        wanted,
        ..options(plays, false)
    };
    let mut player = Player::open(Source::File(path.to_path_buf()), None, options);
    let shown = wait_until(COMES, || {
        player.tick();
        player.frame_pts().is_some()
    });
    assert!(shown, "{} showed no frame", path.display());
    (player, start.elapsed())
}

/// Wait for the subtitles `player` opens with to be picked.
#[track_caller]
fn settled(player: &mut Player) {
    let settled = wait_until(COMES, || {
        player.tick();
        player.subtitles_settled()
    });
    assert!(settled, "its subtitles were never picked");
}

/// How long a picture may take to come, and subtitle files to be found.
const COMES: Duration = Duration::from_secs(10);

#[test]
fn it_plays_before_the_subtitle_files_beside_it_are_found_then_picks_from_them() {
    let files = [
        ("clip.en.srt", "Hello"),
        ("clip.fr.srt", "Bonjour"),
        ("clip.it.srt", "Ciao"),
    ];
    // How long the first frame takes on this machine, its files quick.
    let quick = video_with_subtitle_files("quick-to-open", &files);
    let (_, usual) = first_frame(&quick, Wanted::default(), false);
    // Each takes a second to open, and the one shown three to read.
    let path = slow_beside("slow-to-open", &files, Duration::from_secs(1));
    let english = path.with_file_name("clip.en.srt");
    let read = Duration::from_secs(3);
    external::slow::TO_READ
        .lock()
        .unwrap()
        .push((english, read));

    let (mut player, took) = first_frame(&path, Wanted::default(), false);
    // Not a second later, as waiting for the files would be.
    let at_most = usual + Duration::from_millis(500);
    assert!(
        took < at_most,
        "the first frame took {took:?}, {usual:?} with its files quick"
    );
    settled(&mut player);
    let info = player.info().unwrap();
    let subtitles: Vec<_> = info.tracks(TrackKind::Subtitle).collect();
    // Numbered after its own stream, its video, in turn.
    let numbers: Vec<_> = subtitles.iter().map(|track| track.index).collect();
    assert_eq!(numbers, [1, 2, 3]);
    // English, the first by name, as a file beside it is shown.
    assert_eq!(info.subtitle_track, Some(1));

    player.seek(1.0);
    let hello = wait_until(COMES, || {
        player.tick();
        subtitle_text(&player) == ["Hello"]
    });
    assert!(
        hello,
        "showing {:?} once it was read",
        subtitle_text(&player)
    );
}

#[test]
fn a_share_that_never_answers_holds_up_neither_its_picture_nor_its_own_subtitles() {
    let video = crate::testing::fixture("clip-languages.mkv");
    let beside = [(
        "clip-languages.fr.srt",
        "1\n00:00:00,200 --> 00:00:01,000\nÀ côté\n",
    )];
    let path = in_own_folder(&video, "never-answers", &beside);
    let file = path.with_file_name(beside[0].0);
    let never = Duration::from_secs(3600);
    external::slow::TO_OPEN.lock().unwrap().push((file, never));
    let french = Wanted {
        subtitle_languages: vec!["fre".to_owned()],
        ..Wanted::default()
    };

    let (mut player, took) = first_frame(&path, french, false);
    assert!(
        took < Duration::from_secs(2),
        "the first frame took {took:?}"
    );
    assert!(
        !player.subtitles_settled(),
        "picked before the file beside was waited for"
    );
    settled(&mut player);
    // Its own French subtitles, the file beside it never found.
    let info = player.info().unwrap();
    assert_eq!(info.subtitle_track, Some(4));
    assert_eq!(info.tracks(TrackKind::Subtitle).count(), 2);
    player.seek(0.5);
    let shown = wait_until(COMES, || {
        player.tick();
        subtitle_text(&player) == ["Premier"]
    });
    assert!(shown, "showing {:?}", subtitle_text(&player));

    // Closed, it goes, the search left to end alone.
    let closing = Instant::now();
    drop(player);
    assert!(
        closing.elapsed() < Duration::from_secs(1),
        "{:?}",
        closing.elapsed()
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
    let file = path.with_file_name(beside[0].0);
    external::slow::TO_OPEN
        .lock()
        .unwrap()
        .push((file, Duration::from_secs(1)));
    let french = Wanted {
        subtitle_languages: vec!["fre".to_owned()],
        ..Wanted::default()
    };

    let (mut player, _) = first_frame(&path, french, false);
    // Its own English ones, before the French file beside it, which it
    // would show, is found.
    player.select_track(TrackKind::Subtitle, Some(3));
    settled(&mut player);
    let info = player.info().unwrap();
    assert_eq!(
        info.tracks(TrackKind::Subtitle).count(),
        3,
        "the file's listed"
    );
    assert_eq!(info.subtitle_track, Some(3));
    player.seek(0.5);
    let shown = wait_until(COMES, || {
        player.tick();
        subtitle_text(&player) == ["First"]
    });
    assert!(shown, "showing {:?}", subtitle_text(&player));
}

#[test]
fn subtitles_turned_off_while_it_looks_for_the_files_beside_it_stay_off() {
    let video = crate::testing::fixture("clip-languages.mkv");
    let beside = [(
        "clip-languages.fr.srt",
        "1\n00:00:00,200 --> 00:00:01,000\nÀ côté\n",
    )];
    let path = in_own_folder(&video, "off-while-looking", &beside);
    let file = path.with_file_name(beside[0].0);
    external::slow::TO_OPEN
        .lock()
        .unwrap()
        .push((file, Duration::from_secs(1)));
    let french = Wanted {
        subtitle_languages: vec!["fre".to_owned()],
        ..Wanted::default()
    };

    let (mut player, _) = first_frame(&path, french, false);
    // None show yet: turned off as they are.
    assert_eq!(player.info().unwrap().subtitle_track, None);
    player.select_track(TrackKind::Subtitle, None);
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
    let file = path.with_file_name(beside[0].0);
    external::slow::TO_OPEN
        .lock()
        .unwrap()
        .push((file, Duration::from_secs(1)));
    let french = Wanted {
        subtitle_languages: vec!["fre".to_owned()],
        ..Wanted::default()
    };

    let (mut player, _) = first_frame(&path, french, false);
    let listed = |player: &Player| player.info().unwrap().tracks(TrackKind::Subtitle).count();
    assert_eq!(listed(&player), 2, "the file beside it not found yet");
    player.slow_picking(Duration::from_secs(1));
    // Found, the French file beside it being picked.
    let found = wait_until(COMES, || {
        player.tick();
        listed(&player) == 3
    });
    assert!(found, "the file's listed");
    assert!(!player.subtitles_settled(), "being picked");
    player.select_track(TrackKind::Subtitle, None);
    settled(&mut player);
    for _ in 0..10 {
        player.tick();
        thread::sleep(Duration::from_millis(20));
    }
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
    let file = path.with_file_name(beside[0].0);
    external::slow::TO_OPEN
        .lock()
        .unwrap()
        .push((file, Duration::from_secs(1)));

    // Playing, as its video's packets carry them: two kinds.
    let (mut player, _) = first_frame(&path, Wanted::default(), true);
    let listed = |player: &Player| -> Vec<_> {
        (player.info().unwrap().tracks(TrackKind::Subtitle))
            .map(|track| (track.index, track.file.is_some()))
            .collect()
    };
    let all = wait_until(COMES, || {
        player.tick();
        listed(&player).len() == 3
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
    let file = path.with_file_name(beside[0].0);
    external::slow::TO_OPEN
        .lock()
        .unwrap()
        .push((file, Duration::from_secs(1)));

    // Paused, it decodes only the frames it queues, which carry them.
    let (mut player, _) = first_frame(&path, Wanted::default(), false);
    settled(&mut player);
    let listed = |player: &Player| -> Vec<_> {
        (player.info().unwrap().tracks(TrackKind::Subtitle))
            .map(|track| (track.index, track.file.is_some()))
            .collect()
    };
    let all = wait_until(COMES, || {
        player.tick();
        listed(&player).len() > 1
    });
    assert!(all, "listed {:?}", listed(&player));
    assert_eq!(listed(&player)[..2], [(1, true), (2, false)]);
}
