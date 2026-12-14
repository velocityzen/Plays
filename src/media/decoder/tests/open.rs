use std::fs;
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use super::open_input;
use crate::files;
use crate::media::external;
use crate::media::picking::Wanted;
use crate::media::player::{Player, PlayerOptions};
use crate::media::source::Source;
use crate::media::tests::made::in_own_folder;
use crate::media::tests::{options, subtitle_text, until, until_shown, video_with_subtitle_files};
use crate::media::tracks::TrackKind;
use crate::testing::{Gate, News};

#[test]
fn closed_while_looking_for_subtitle_files_it_waits_for_them_no_longer() {
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc::sync_channel;

    // A search that never ends, as on a share that's stopped answering.
    let (_searching, looking) = sync_channel::<Vec<u8>>(1);
    let stopped = AtomicBool::new(false);
    // Rung each time it looks whether it's closed.
    let asked = News::default();
    thread::scope(|scope| {
        let (stopped, asked) = (&stopped, &asked);
        let waiting = scope.spawn(move || {
            super::found(&looking, || {
                asked.ring();
                stopped.load(Ordering::Relaxed)
            })
        });
        // Asked twice, it waited between.
        asked.until(|| asked.seen() >= 2);
        assert!(!waiting.is_finished(), "it waits while it's open");
        stopped.store(true, Ordering::Relaxed);
        assert!(waiting.join().unwrap().is_err());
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
    use crate::media::Player;
    use crate::media::tests::{http, options, stream_media, until};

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
        until(player, |player| {
            assert_eq!(player.error(), None);
            !player.is_buffering() && player.frame_pts().is_some()
        });
        player.frame_pts().unwrap()
    };
    landed(&mut player);
    assert!(player.is_live());
    for gone_live in [false, true] {
        if gone_live {
            player.seek(100.0);
            landed(&mut player);
        }
        // Its server never answers: it lands once it gives the wait up.
        hold.next("/live.m3u8");
        hold.until_held();
        player.seek(-0.5);
        let back = landed(&mut player);
        assert!(
            (back + 0.5).abs() < 0.1,
            "half a second back, not {back}, gone live {gone_live}"
        );
    }
}

/// The file beside a video at `path` named `name`, its opening held, as
/// on a share that's yet to answer.
fn held_beside(path: &Path, name: &str) -> Arc<Gate> {
    external::slow::held_opening(path.with_file_name(name))
}

/// `path` opened as `wanted` wants, paused unless it `plays`, once it
/// shows a frame.
fn first_frame(path: &Path, wanted: Wanted, plays: bool) -> Player {
    let options = PlayerOptions {
        wanted,
        ..options(plays, false)
    };
    let mut player = Player::open(Source::File(path.to_path_buf()), None, options);
    until_shown(&mut player);
    player
}

/// Wait for the subtitles `player` opens with to be picked.
fn settled(player: &mut Player) {
    until(player, |player| player.subtitles_settled());
}

/// Wait till `player` shows `text`.
fn shows(player: &mut Player, text: &str) {
    until(player, |player| subtitle_text(player) == [text]);
}

#[test]
fn it_plays_before_the_subtitle_files_beside_it_are_found_then_picks_from_them() {
    let files = [
        ("clip.en.srt", "Hello"),
        ("clip.fr.srt", "Bonjour"),
        ("clip.it.srt", "Ciao"),
    ];
    // Each yet to open, and the one shown to read.
    let path = video_with_subtitle_files("slow-to-open", &files);
    let opening: Vec<_> = (files.iter())
        .map(|(name, _)| held_beside(&path, name))
        .collect();
    let english = path.with_file_name("clip.en.srt");
    let reading = external::slow::held_reading(english);

    // Shown while they are.
    let mut player = first_frame(&path, Wanted::default(), false);
    assert!(!player.subtitles_settled());
    for gate in &opening {
        gate.open();
    }
    reading.open();
    settled(&mut player);
    let info = player.info().unwrap();
    let subtitles: Vec<_> = info.tracks(TrackKind::Subtitle).collect();
    // Numbered after its own stream, its video, in turn.
    let numbers: Vec<_> = subtitles.iter().map(|track| track.index).collect();
    assert_eq!(numbers, [1, 2, 3]);
    // English, the first by name, as a file beside it is shown.
    assert_eq!(info.subtitle_track, Some(1));

    player.seek(1.0);
    shows(&mut player, "Hello");
}

#[test]
fn a_share_that_never_answers_holds_up_neither_its_picture_nor_its_own_subtitles() {
    let video = crate::testing::fixture("clip-languages.mkv");
    let beside = [(
        "clip-languages.fr.srt",
        "1\n00:00:00,200 --> 00:00:01,000\nÀ côté\n",
    )];
    let path = in_own_folder(&video, "never-answers", &beside);
    let _never = held_beside(&path, beside[0].0);
    let french = Wanted {
        subtitle_languages: vec!["fre".to_owned()],
        ..Wanted::default()
    };

    let mut player = first_frame(&path, french, false);
    assert!(
        !player.subtitles_settled(),
        "picked before the file beside was waited for"
    );
    // Waited for long enough.
    player.shared().stop_waiting_for_files();
    settled(&mut player);
    // Its own French subtitles, the file beside it never found.
    let info = player.info().unwrap();
    assert_eq!(info.subtitle_track, Some(4));
    assert_eq!(info.tracks(TrackKind::Subtitle).count(), 2);
    player.seek(0.5);
    shows(&mut player, "Premier");

    // Closed, it goes, the search left to end alone: it never does.
    drop(player);
}

#[test]
fn subtitles_picked_while_it_looks_for_the_files_beside_it_stay_picked() {
    let video = crate::testing::fixture("clip-languages.mkv");
    let beside = [(
        "clip-languages.fr.srt",
        "1\n00:00:00,200 --> 00:00:01,000\nÀ côté\n",
    )];
    let path = in_own_folder(&video, "picked-while-looking", &beside);
    let opening = held_beside(&path, beside[0].0);
    let french = Wanted {
        subtitle_languages: vec!["fre".to_owned()],
        ..Wanted::default()
    };

    let mut player = first_frame(&path, french, false);
    // Its own English ones, before the French file beside it, which it
    // would show, is found.
    player.select_track(TrackKind::Subtitle, Some(3));
    opening.open();
    settled(&mut player);
    let info = player.info().unwrap();
    assert_eq!(
        info.tracks(TrackKind::Subtitle).count(),
        3,
        "the file's listed"
    );
    assert_eq!(info.subtitle_track, Some(3));
    player.seek(0.5);
    shows(&mut player, "First");
}

#[test]
fn subtitles_turned_off_while_it_looks_for_the_files_beside_it_stay_off() {
    let video = crate::testing::fixture("clip-languages.mkv");
    let beside = [(
        "clip-languages.fr.srt",
        "1\n00:00:00,200 --> 00:00:01,000\nÀ côté\n",
    )];
    let path = in_own_folder(&video, "off-while-looking", &beside);
    let opening = held_beside(&path, beside[0].0);
    let french = Wanted {
        subtitle_languages: vec!["fre".to_owned()],
        ..Wanted::default()
    };

    let mut player = first_frame(&path, french, false);
    // None show yet: turned off as they are.
    assert_eq!(player.info().unwrap().subtitle_track, None);
    player.select_track(TrackKind::Subtitle, None);
    opening.open();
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
    let opening = held_beside(&path, beside[0].0);
    let french = Wanted {
        subtitle_languages: vec!["fre".to_owned()],
        ..Wanted::default()
    };

    let mut player = first_frame(&path, french, false);
    let listed = |player: &Player| player.info().unwrap().tracks(TrackKind::Subtitle).count();
    assert_eq!(listed(&player), 2, "the file beside it not found yet");
    player.shared().pick_gate().hold();
    opening.open();
    // Found, the French file beside it being picked.
    player.shared().pick_gate().until_waiting(1);
    until(&mut player, |player| listed(player) == 3);
    assert!(!player.subtitles_settled(), "being picked");
    player.select_track(TrackKind::Subtitle, None);
    player.shared().pick_gate().open();
    settled(&mut player);
    // What it says it plays once its decode thread has done the pick.
    let waits = player.decoder_waits();
    until(&mut player, |player| player.decoder_waits() > waits + 1);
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
    let opening = held_beside(&path, beside[0].0);

    // Playing, as its video's packets carry them: two kinds.
    let mut player = first_frame(&path, Wanted::default(), true);
    opening.open();
    let listed = |player: &Player| -> Vec<_> {
        (player.info().unwrap().tracks(TrackKind::Subtitle))
            .map(|track| (track.index, track.file.is_some()))
            .collect()
    };
    until(&mut player, |player| listed(player).len() == 3);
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
    let opening = held_beside(&path, beside[0].0);

    // Paused, it decodes only the frames it queues, which carry them.
    let mut player = first_frame(&path, Wanted::default(), false);
    opening.open();
    settled(&mut player);
    let listed = |player: &Player| -> Vec<_> {
        (player.info().unwrap().tracks(TrackKind::Subtitle))
            .map(|track| (track.index, track.file.is_some()))
            .collect()
    };
    until(&mut player, |player| listed(player).len() > 1);
    assert_eq!(listed(&player)[..2], [(1, true), (2, false)]);
}
