use std::io::Write;
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::sync::mpsc;

use serde_json::json;

use super::*;

#[test]
fn a_commands_paths_go_in_full_and_the_rest_as_given() {
    let here = std::env::current_dir().unwrap();
    let full = |path: &str| here.join(path).display().to_string();
    let home = dirs::home_dir()
        .unwrap()
        .join("Movies")
        .display()
        .to_string();
    let args = json!({
        "urls": ["clip.mkv", "~/Movies", "/media/a.mkv", "https://example.com/live.m3u8",
            "file:///media/b.mkv", 2],
        "kind": "video.mkv",
    });
    assert_eq!(
        full_paths("app.open", args),
        json!({
            "urls": [full("clip.mkv"), home, "/media/a.mkv", "https://example.com/live.m3u8",
                "file:///media/b.mkv", 2],
            "kind": "video.mkv",
        }),
        "only urls is paths"
    );
    let args = json!({"path": "a.mkv"});
    assert_eq!(
        full_paths("block.playback.play_file", args),
        json!({"path": full("a.mkv")})
    );

    for (command, args) in [
        ("window.rename", json!({"label": "a.mkv"})),
        ("app.open", json!(null)),
        ("app.open", json!({})),
        ("playback.nope", json!({"path": "a.mkv"})),
    ] {
        assert_eq!(full_paths(command, args.clone()), args, "{command} {args}");
    }
}

/// A file whose name isn't UTF-8 is handed over by its `file://` URL,
/// which opens it whole, and two such names apart; a URL is handed over
/// as given, and something with `://` in it that isn't UTF-8 is a file's
/// name, as `plays` opens it.
#[test]
fn a_file_whose_name_isnt_utf8_is_handed_over_whole() {
    use std::os::unix::ffi::OsStrExt;
    let here = std::env::current_dir().unwrap();
    let one = OsStr::from_bytes(b"clip\xff.mp4");
    let other = OsStr::from_bytes(b"clip\xfe.mp4");
    let handed = address(one);
    assert!(handed.starts_with("file:///"), "{handed}");
    assert_ne!(handed, address(other));
    assert_eq!(
        crate::media::Source::from_open_url(&handed),
        Some(crate::media::Source::File(here.join(one)))
    );

    let url = OsStr::new("https://example.com/live.m3u8");
    assert_eq!(address(url), "https://example.com/live.m3u8");
    let named = OsStr::from_bytes(b"a\xff://b.mp4");
    assert_eq!(
        crate::media::Source::from_open_url(&address(named)),
        Some(crate::media::Source::File(here.join(named)))
    );
}

/// A Plays at a socket of the test's own that says `lines` to the one
/// client that connects, once it's read what it asks if `asked`, then
/// closes the connection: told once it has.
fn saying(
    name: &str,
    asked: bool,
    lines: &'static [&'static str],
) -> (PathBuf, mpsc::Receiver<()>) {
    let path = crate::api::socket::tests::socket(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let listener = UnixListener::bind(&path).unwrap();
    let (closed, closing) = mpsc::channel();
    thread::spawn(move || {
        let (mut client, _) = listener.accept().unwrap();
        if asked {
            let mut reader = BufReader::new(&client);
            reader.read_line(&mut String::new()).unwrap();
        }
        for line in lines {
            writeln!(client, "{line}").unwrap();
        }
        client.shutdown(Shutdown::Both).ok();
        drop(client);
        closed.send(()).ok();
    });
    (path, closing)
}

const SHUT_OUT: &str =
    r#"{"id": null, "error": "failed", "message": "64 clients are connected to Plays"}"#;

/// Plays shutting a client out, as it has as many as it takes, is why
/// what it asked fails: said as it asked, answers to no request of its
/// own first, or before, the connection closed before it could ask. An
/// answer to what it asked is taken as ever, and a Plays gone saying
/// nothing is gone.
#[test]
fn a_client_shut_out_is_told_why() {
    let shut_out = |result: Result<Value, Failure>| match result {
        Err(Failure::Command(api::Error::Failed { message })) => {
            assert_eq!(message, "64 clients are connected to Plays");
        }
        other => panic!("{other:?}"),
    };
    let (path, _) = saying(
        "shut-out",
        true,
        &[r#"{"id": 7, "result": true}"#, SHUT_OUT],
    );
    shut_out(Client::connect(&path).unwrap().hello());

    let (path, closing) = saying("shut-out-first", false, &[SHUT_OUT]);
    let mut client = Client::connect(&path).unwrap();
    closing.recv_timeout(Duration::from_secs(5)).unwrap();
    shut_out(client.hello());

    let (path, _) = saying(
        "seated",
        true,
        &[r#"{"id": 1, "result": {"pid": 1}}"#, SHUT_OUT],
    );
    let hello = Client::connect(&path).unwrap().hello().unwrap();
    assert_eq!(hello, json!({"pid": 1}), "its own answer");

    let (path, closing) = saying("gone-first", false, &[]);
    let mut client = Client::connect(&path).unwrap();
    closing.recv_timeout(Duration::from_secs(5)).unwrap();
    let gone = client.hello().unwrap_err();
    assert!(
        matches!(gone, Failure::Unreachable(_) | Failure::Closed),
        "gone, saying nothing: {gone:?}"
    );
}

/// On a connection read on a thread of its own, why it was shut out is
/// heard before it closes, after what came before; answers come by id.
#[test]
fn a_connection_read_apart_hears_why_it_was_shut_out() {
    let (path, _) = saying(
        "shut-out-reading",
        false,
        &[
            r#"{"type": "app.quit", "payload": {}}"#,
            r#"{"id": 1, "result": 2}"#,
            SHUT_OUT,
        ],
    );
    let (heard, hearing) = mpsc::channel();
    let _reading = Reading::connect(&path, move |said| heard.send(said).is_ok()).unwrap();
    let next = || hearing.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(matches!(next(), Ok(Said::Event(kind, _)) if kind == "app.quit"));
    assert!(matches!(next(), Ok(Said::Answer(id, Ok(answer))) if id == 1 && answer == 2));
    assert!(matches!(
        next(),
        Err(Failure::Command(api::Error::Failed { message }))
            if message == "64 clients are connected to Plays"
    ));
    assert!(matches!(next(), Err(Failure::Closed)));
}
