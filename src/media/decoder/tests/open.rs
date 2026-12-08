use std::fs;
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use super::open_input;
use crate::files;
use crate::media::source::Source;

#[test]
fn closed_while_looking_for_subtitle_files_it_waits_for_them_no_longer() {
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc::sync_channel;
    use std::time::{Duration, Instant};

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
