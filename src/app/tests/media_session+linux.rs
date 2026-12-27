//! The media player as the desktop sees it: asked over a connection with no
//! bus, and found on a bus of a test's own.

use std::collections::BTreeSet;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::os::unix::fs::MetadataExt as _;
use std::os::unix::net::UnixStream;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use airplay::{NowPlaying, Progress};
use futures::executor::block_on;
use test_skipped::Need;
use zbus::fdo::{DBusProxy, PropertiesProxy};
use zbus::{Guid, OwnedVariant, Proxy};

use super::*;
use crate::app::media_session::{Beside, Kind};
use crate::id::Id;

const PLAYER: &str = "org.mpris.MediaPlayer2.Player";

/// Ten seconds into the paused file `opening`, a minute long, of a block.
fn paused(opening: u64) -> Showing {
    Showing {
        track: Track {
            block: Id::of(0xab),
            opening,
        },
        now: NowPlaying {
            title: "Tone".into(),
            artist: Some("Plays".into()),
            album: Some("Fixtures".into()),
            artwork: None,
            playing: false,
            progress: Some(Progress {
                position: 10.0,
                at: Instant::now(),
                speed: 0.0,
                duration: 60.0,
            }),
        },
        kind: Kind::Sound,
        live: false,
        beside: Beside {
            previous: false,
            next: true,
        },
        speed: 1.5,
        volume: 0.5,
    }
}

/// A picture, as far as its first bytes say.
fn cover(last: u8) -> Artwork {
    Artwork {
        kind: "image/png",
        bytes: Arc::from([b"\x89PNG\r\n\x1a\n".as_slice(), &[last]].concat()),
    }
}

/// A media player served on a thread, and what a desktop asks it with.
struct Served {
    desktop: Connection,
    changes: UnboundedSender<Option<Showing>>,
    asks: UnboundedReceiver<Ask>,
    thread: JoinHandle<zbus::Result<()>>,
}

impl Served {
    /// Serves over `connection` to `desktop`, its covers in `folder`.
    fn start(
        connection: connection::Builder<'static>,
        desktop: connection::Builder<'static>,
        folder: Option<PathBuf>,
    ) -> Self {
        let (changes, changed) = mpsc::unbounded();
        let (asks, asked) = mpsc::unbounded();
        let thread =
            thread::spawn(move || block_on(serve(connection, Covers::new(folder), changed, asks)));
        Self {
            desktop: block_on(desktop.build()).unwrap(),
            changes,
            asks: asked,
            thread,
        }
    }

    /// Serves with no bus between the two.
    fn alone(folder: Option<PathBuf>) -> Self {
        let (player, desktop) = UnixStream::pair().unwrap();
        Self::start(
            connection::Builder::unix_stream(player)
                .server(Guid::generate())
                .p2p(),
            connection::Builder::unix_stream(desktop).p2p(),
            folder,
        )
    }

    fn proxy(&self, interface: &'static str) -> Proxy<'static> {
        block_on(async {
            zbus::proxy::Builder::new(&self.desktop)
                .destination(NAME)
                .path(PATH)
                .interface(interface)
                .cache_properties(zbus::proxy::CacheProperties::No)
                .build()
                .await
        })
        .unwrap()
    }

    fn player(&self) -> Proxy<'static> {
        self.proxy(PLAYER)
    }

    /// Show `showing`, and return the properties that it says changed, up
    /// to `last`.
    fn show(&self, showing: Option<Showing>, last: &str) -> BTreeSet<String> {
        block_on(async {
            let properties = PropertiesProxy::new(&self.desktop, NAME, PATH).await?;
            let mut told = properties.receive_properties_changed().await?;
            self.changes.unbounded_send(showing).unwrap();
            let mut changed = BTreeSet::new();
            while !changed.contains(last) {
                let signal = told.next().await.unwrap();
                let names = signal.args()?.changed_properties().clone();
                changed.extend(names.into_keys().map(str::to_owned));
            }
            Ok::<_, zbus::Error>(changed)
        })
        .unwrap()
    }

    /// Call `method`, and return once it's done.
    fn call<B>(&self, method: &str, with: &B) -> zbus::Result<()>
    where
        B: serde::Serialize + zbus::DynamicType,
    {
        block_on(self.player().call_method(method, with)).map(drop)
    }

    /// What it asked for since the last time.
    fn asked(&mut self) -> Vec<Ask> {
        std::iter::from_fn(|| self.asks.try_recv().ok()).collect()
    }

    /// End it, as Plays quits.
    fn end(self) {
        drop(self.changes);
        self.thread.join().unwrap().unwrap();
    }
}

fn get<T>(player: &Proxy<'_>, property: &str) -> T
where
    T: serde::de::DeserializeOwned + zbus::Type,
{
    block_on(player.get_property(property)).unwrap()
}

fn metadata(player: &Proxy<'_>) -> HashMap<String, OwnedVariant> {
    get(player, "Metadata")
}

#[test]
fn a_song_is_told_as_mpris_has_it() {
    let served = Served::alone(None);
    served.show(Some(paused(3)), "CanSeek");
    let player = served.player();
    assert_eq!(get::<String>(&player, "PlaybackStatus"), "Paused");
    assert_eq!(get::<i64>(&player, "Position"), 10_000_000);
    assert_eq!(get::<f64>(&player, "Rate"), 1.5);
    assert_eq!(get::<f64>(&player, "Volume"), 0.5);
    assert!(get::<bool>(&player, "CanGoNext"));
    assert!(!get::<bool>(&player, "CanGoPrevious"));
    assert!(get::<bool>(&player, "CanSeek"));
    let expected = HashMap::from([
        ("mpris:trackid", Variant::from(path_of(paused(3).track))),
        ("mpris:length", Variant::from(60_000_000_i64)),
        ("xesam:title", Variant::from("Tone")),
        ("xesam:artist", Variant::from(vec!["Plays"])),
        ("xesam:album", Variant::from("Fixtures")),
    ]);
    let told = metadata(&player);
    let told: HashMap<&str, Variant<'_>> = (told.iter())
        .map(|(key, value)| (key.as_str(), Variant::try_from(value).unwrap()))
        .collect();
    assert_eq!(told, expected);
    let app = served.proxy("org.mpris.MediaPlayer2");
    assert_eq!(get::<String>(&app, "Identity"), "Plays");
    assert_eq!(get::<String>(&app, "DesktopEntry"), "plays");
    served.end();
}

/// With no file open, it plays nothing, and nothing asks for what it can't
/// do.
#[test]
fn nothing_shown_is_a_stopped_player_with_no_track() {
    let served = Served::alone(None);
    served.show(Some(paused(0)), "CanSeek");
    served.show(None, "CanSeek");
    let player = served.player();
    assert_eq!(get::<String>(&player, "PlaybackStatus"), "Stopped");
    assert!(!get::<bool>(&player, "CanPlay"));
    let track = metadata(&player).remove("mpris:trackid").unwrap();
    let track = OwnedObjectPath::try_from(track).unwrap();
    assert_eq!(track.as_str(), NO_TRACK);
    served.end();
}

/// Only what changed is told: played on, a paused song has the same tags.
#[test]
fn only_what_changed_is_told() {
    let served = Served::alone(None);
    served.show(Some(paused(0)), "CanSeek");
    let mut playing = paused(0);
    playing.now.playing = true;
    let told = served.show(Some(playing.clone()), "PlaybackStatus");
    assert_eq!(told, BTreeSet::from(["PlaybackStatus".to_owned()]));
    playing.volume = 1.0;
    let told = served.show(Some(playing), "Volume");
    assert_eq!(told, BTreeSet::from(["Volume".to_owned()]));
    served.end();
}

/// A seek is told with where it went. Another file is not a seek.
#[test]
fn a_seek_is_told() {
    let served = Served::alone(None);
    served.show(Some(paused(0)), "CanSeek");
    let player = served.player();
    let mut seeks = block_on(player.receive_signal("Seeked")).unwrap();
    let mut next = paused(1);
    next.now.progress.as_mut().unwrap().position = 0.0;
    served.show(Some(next.clone()), "Metadata");
    next.now.progress.as_mut().unwrap().position = 30.0;
    served.changes.unbounded_send(Some(next)).unwrap();
    let told = block_on(seeks.next()).unwrap();
    assert_eq!(told.body().deserialize::<i64>().unwrap(), 30_000_000);
    served.end();
}

#[test]
fn what_the_desktop_asks_for_is_passed_on() {
    let mut served = Served::alone(None);
    served.show(Some(paused(0)), "CanSeek");
    for method in ["PlayPause", "Play", "Pause", "Stop", "Next", "Previous"] {
        served.call(method, &()).unwrap();
    }
    served.call("Seek", &(-5_000_000_i64)).unwrap();
    let track = path_of(paused(0).track);
    served
        .call("SetPosition", &(&track, 20_000_000_i64))
        .unwrap();
    let player = served.player();
    block_on(player.set_property("Volume", 0.25)).unwrap();
    block_on(player.set_property("Rate", 2.0)).unwrap();
    let app = served.proxy("org.mpris.MediaPlayer2");
    block_on(app.call_method("Raise", &())).unwrap();
    block_on(app.call_method("Quit", &())).unwrap();
    assert_eq!(
        served.asked(),
        [
            Ask::PlayPause,
            Ask::Play,
            Ask::Pause,
            Ask::Pause,
            Ask::Next,
            Ask::Previous,
            Ask::SeekBy(-5.0),
            Ask::SeekTo(20.0),
            Ask::SetVolume(0.25),
            Ask::SetSpeed(2.0),
            Ask::Raise,
            Ask::Quit,
        ]
    );
    served.end();
}

/// A position for the song before, or outside of this one, changes nothing,
/// nor does a seek in what has no length.
#[test]
fn a_position_that_makes_no_sense_is_let_be() {
    let mut served = Served::alone(None);
    served.show(Some(paused(1)), "CanSeek");
    let (before, now) = (path_of(paused(0).track), path_of(paused(1).track));
    served.call("SetPosition", &(&before, 1_i64)).unwrap();
    served.call("SetPosition", &(&now, -1_i64)).unwrap();
    served.call("SetPosition", &(&now, 60_000_001_i64)).unwrap();
    let mut live = paused(1);
    live.now.progress = None;
    served.show(Some(live), "CanSeek");
    served.call("Seek", &1_i64).unwrap();
    served.call("SetPosition", &(&now, 1_i64)).unwrap();
    assert_eq!(served.asked(), []);
    assert_eq!(get::<i64>(&served.player(), "Position"), 0);
    let refused = served.call("OpenUri", &"file:///tone.m4a").unwrap_err();
    assert!(refused.to_string().contains("NotSupported"), "{refused}");
    served.end();
}

/// The cover is a file while it shows, and no longer.
#[test]
fn a_cover_is_a_file_while_it_shows() {
    let folder = crate::files::test_folder("mpris-covers");
    let served = Served::alone(Some(folder.clone()));
    let files = || -> Vec<Vec<u8>> {
        (std::fs::read_dir(&folder).unwrap())
            .map(|file| std::fs::read(file.unwrap().path()).unwrap())
            .collect()
    };
    let shown = |cover: Artwork, last: &str| {
        let mut showing = paused(0);
        showing.now.artwork = Some(cover);
        served.show(Some(showing), last);
        let url = metadata(&served.player()).remove("mpris:artUrl").unwrap();
        String::try_from(url).unwrap()
    };
    let first = shown(cover(1), "CanSeek");
    assert_eq!(files(), [cover(1).bytes.to_vec()]);
    let second = shown(cover(2), "Metadata");
    assert_ne!(first, second, "a desktop keeps the picture of a URL");
    assert_eq!(files(), [cover(2).bytes.to_vec()]);
    let path = url::Url::parse(&second).unwrap().to_file_path().unwrap();
    assert_eq!(std::fs::read(path).unwrap(), &cover(2).bytes[..]);
    served.end();
    assert_eq!(files(), [] as [Vec<u8>; 0]);
}

/// A cover that can't be written is left out, and the song still shows.
#[test]
fn a_cover_with_nowhere_to_go_is_left_out() {
    let file = crate::files::test_folder("mpris-no-folder").join("file");
    crate::files::write_whole(&file, b"no folder").unwrap();
    let served = Served::alone(Some(file));
    let mut showing = paused(0);
    showing.now.artwork = Some(cover(1));
    served.show(Some(showing), "CanSeek");
    let told = metadata(&served.player());
    assert!(!told.contains_key("mpris:artUrl"));
    assert!(told.contains_key("xesam:title"));
    served.end();
}

/// A D-Bus message, in its bytes, that asks for an answer. Its header has a
/// field besides, with a code that D-Bus does not have.
fn ping_with_an_unknown_field() -> Vec<u8> {
    let mut fields = Vec::new();
    for (code, kind, text) in [
        (1, b'o', PATH),
        (2, b's', "org.freedesktop.DBus.Peer"),
        (3, b's', "Ping"),
        (200, b's', "unknown"),
    ] {
        fields.resize(fields.len().next_multiple_of(8), 0);
        fields.extend([code, 1, kind, 0]);
        fields.extend(u32::try_from(text.len()).unwrap().to_le_bytes());
        fields.extend(text.as_bytes());
        fields.push(0);
    }
    // Little-endian, a method call, no flags, version 1, no body, serial 1.
    let mut message = vec![b'l', 1, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0];
    message.extend(u32::try_from(fields.len()).unwrap().to_le_bytes());
    message.extend(fields);
    message.resize(message.len().next_multiple_of(8), 0);
    message
}

/// Any program on the bus can send a header field that no one knows. It is
/// passed over, and the media controls stay.
#[test]
fn a_message_with_an_unknown_header_field_is_answered() {
    let (player, desktop) = UnixStream::pair().unwrap();
    let player = connection::Builder::unix_stream(player)
        .server(Guid::generate())
        .p2p();
    let (changes, changed) = mpsc::unbounded();
    let (asks, _asked) = mpsc::unbounded();
    let thread = thread::spawn(move || block_on(serve(player, Covers::new(None), changed, asks)));

    let mut told = BufReader::new(&desktop);
    let user = std::fs::metadata("/proc/self").unwrap().uid().to_string();
    let user: String = user.bytes().map(|digit| format!("{digit:x}")).collect();
    write!(&desktop, "\0AUTH EXTERNAL {user}\r\n").unwrap();
    let mut accepted = String::new();
    told.read_line(&mut accepted).unwrap();
    assert!(accepted.starts_with("OK "), "{accepted}");
    (&desktop).write_all(b"BEGIN\r\n").unwrap();

    (&desktop).write_all(&ping_with_an_unknown_field()).unwrap();
    let mut answer = [0; 2];
    told.read_exact(&mut answer).unwrap();
    assert_eq!(answer, [b'l', 2], "not a method's return");
    drop(changes);
    thread.join().unwrap().unwrap();
}

/// A bus of a test's own.
struct Bus {
    daemon: Child,
    address: String,
}

impl Bus {
    /// Starts it, or says why the test is skipped.
    fn start() -> Option<Self> {
        let started = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        let mut daemon = match started {
            Ok(daemon) => daemon,
            Err(err) => {
                test_skipped::skip(Need::Bus, &format!("dbus-daemon can't start: {err}"));
                return None;
            }
        };
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        assert!(!address.trim().is_empty(), "dbus-daemon said no address");
        Some(Self {
            daemon,
            address: address.trim().to_owned(),
        })
    }

    fn connect(&self) -> connection::Builder<'static> {
        connection::Builder::address(self.address.as_str())
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        self.daemon.kill().ok();
        self.daemon.wait().ok();
    }
}

/// The desktop finds Plays by its name while a file is open. Where another
/// Plays has that name, this one has its own, which starts the same.
#[test]
fn plays_is_on_the_bus_while_a_file_is_open() {
    let Some(bus) = Bus::start() else {
        return;
    };
    let folder = crate::files::test_folder("mpris-bus");
    let served = Served::start(bus.connect(), bus.connect(), Some(folder));
    let names = block_on(DBusProxy::new(&served.desktop)).unwrap();
    let mut owners = block_on(names.receive_name_owner_changed()).unwrap();
    // The next name of a player that is taken or let go, and whether taken.
    let mut next = || loop {
        let change = block_on(owners.next()).unwrap();
        let change = change.args().unwrap();
        if change.name().starts_with(NAME) {
            return (change.name().to_string(), change.new_owner().is_some());
        }
    };
    let show = |showing| served.changes.unbounded_send(showing).unwrap();
    show(Some(paused(0)));
    assert_eq!(next(), (NAME.to_owned(), true));
    show(None);
    assert_eq!(next(), (NAME.to_owned(), false));

    let other = block_on(bus.connect().build()).unwrap();
    block_on(other.request_name(NAME)).unwrap();
    assert_eq!(next(), (NAME.to_owned(), true));
    show(Some(paused(0)));
    let own = format!("{NAME}.instance{}", std::process::id());
    assert_eq!(next(), (own.clone(), true));
    served.end();
    assert_eq!(next(), (own, false));
}
