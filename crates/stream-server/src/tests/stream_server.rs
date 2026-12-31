//! Serving the fixtures over HTTP, and reading back what comes out.

use std::fs;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use effects::Effects;
use ffmpeg::codec::Id;
use ffmpeg::ffi;
use ffmpeg::media::Type;
use ffmpeg_next as ffmpeg;
use network::lock;

use crate::encode::Colors;
use crate::http;
use crate::served::Table;
use crate::testing::nothing_listens_at;
use crate::{
    AudioCodec, AudioPlan, CastRequest, Container, Delivery, Error, MediaInfo, Pick, Profile,
    Segments, Served, Server, Source, SubtitleSource, VideoCodec, VideoPlan,
};

#[cfg(target_os = "macos")]
#[path = "stream_server+macos.rs"]
mod macos;

/// This computer, as a device: on no port in particular.
pub(super) const LOCALHOST: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);

pub(super) fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

/// The fixture `name` streamed straight over TCP from this computer, as a
/// live stream comes, to whoever connects: a stream reaches no file.
pub(super) fn streamed(name: &str) -> String {
    let body = fs::read(fixture(name)).unwrap();
    let listening = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = listening.local_addr().unwrap();
    thread::spawn(move || {
        for stream in listening.incoming() {
            stream.and_then(|mut stream| stream.write_all(&body)).ok();
        }
    });
    format!("tcp://{address}")
}

/// A file put in `ignore/`, as big or someone else's to give out, where it
/// has been; none, said so, where it hasn't.
pub(crate) fn ignored(name: &str) -> Option<PathBuf> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../ignore")
        .join(name);
    let there = path.is_file();
    if !there {
        test_skipped::skip(
            test_skipped::Need::Assets,
            &format!("{name} isn't in ignore"),
        );
    }
    there.then_some(path)
}

/// A server with one-second segments, so the two-second fixtures have two.
pub(super) fn server() -> Server {
    serving(LOCALHOST, 1.0)
}

/// A server at `address`, with segments about `segment` seconds long, its
/// casts in a table of its own.
pub(crate) fn serving(address: SocketAddr, segment: f64) -> Server {
    let served = Mutex::new(Served::default());
    let table = Table::new(move |work| work(&mut lock(&served)));
    Server::segmented(address, segment, table)
}

pub(super) fn cast(server: &mut Server, name: &str, profile: Profile) -> crate::Cast {
    server
        .add(
            CastRequest::new(Source::File(fixture(name)), profile),
            LOCALHOST,
        )
        .expect("the fixture casts")
}

/// A device that plays HLS of this kind and nothing as a file.
pub(super) fn hls(segments: Segments) -> Profile {
    Profile {
        files: Vec::new(),
        hls: Some(segments),
        ..Profile::default()
    }
}

/// Each source an opener opened, and whether it was to stop at once.
pub(super) type Noted = Arc<std::sync::Mutex<Vec<(String, bool)>>>;

/// An opener that notes each source it opens, and whether it was to stop
/// reading it at once, then opens it with FFmpeg; or refuses all with
/// `refusal`.
pub(super) fn noting(refusal: Option<&'static str>) -> (crate::Opener, Noted) {
    let opened = Arc::new(std::sync::Mutex::new(Vec::new()));
    let noted = Arc::clone(&opened);
    let opener = crate::Opener::new(move |source: &Source, _, stopped: crate::Stopped| {
        network::lock(&noted).push((source.location(), stopped()));
        if let Some(refusal) = refusal {
            return Err(refusal.to_owned());
        }
        let Source::File(path) = source else {
            return Err("no stream here".to_owned());
        };
        let options = ffmpeg_next::Dictionary::new();
        ffmpeg_safe::input_file_with(path, move || stopped(), options)
            .map(crate::Opened::from)
            .map_err(|err| err.to_string())
    });
    (opener, opened)
}

pub(super) struct Reply {
    pub(super) status: u16,
    pub(super) headers: Vec<(String, String)>,
    pub(super) body: Vec<u8>,
}

impl Reply {
    pub(super) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    pub(super) fn text(&self) -> String {
        String::from_utf8(self.body.clone()).expect("text")
    }
}

/// Send raw request text to the server at `url`'s host; all it answers.
fn exchange(url: &str, request: &str) -> Vec<u8> {
    let host = url
        .strip_prefix("http://")
        .unwrap()
        .split('/')
        .next()
        .unwrap();
    let mut stream = TcpStream::connect(host).unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut all = Vec::new();
    stream.read_to_end(&mut all).unwrap();
    all
}

fn request(method: &str, url: &str, headers: &[(&str, &str)]) -> Reply {
    reply(&exchange(url, &request_text(method, url, headers)))
}

/// The text of a request for `url`.
fn request_text(method: &str, url: &str, headers: &[(&str, &str)]) -> String {
    let (_, rest) = url.split_once("://").unwrap();
    let (host, path) = rest.split_once('/').unwrap();
    let mut text = format!("{method} /{path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n");
    for (name, value) in headers {
        text.push_str(&format!("{name}: {value}\r\n"));
    }
    text.push_str("\r\n");
    text
}

/// What `all` answers.
fn reply(all: &[u8]) -> Reply {
    let split = all
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("a response head");
    let head = String::from_utf8(all[..split].to_vec()).unwrap();
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .unwrap()
        .split(' ')
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_owned(), value.trim().to_owned()))
        .collect();
    Reply {
        status,
        headers,
        body: all[split + 4..].to_vec(),
    }
}

pub(super) fn get(url: &str) -> Reply {
    request("GET", url, &[])
}

/// `url` over TLS, from a server that proves itself with `certificate`, as
/// PEM; an error where it doesn't.
pub(super) fn try_get_proven(certificate: &str, url: &str) -> std::io::Result<Reply> {
    let mut stream = proven(certificate, url);
    stream.write_all(request_text("GET", url, &[]).as_bytes())?;
    let mut all = Vec::new();
    stream.read_to_end(&mut all)?;
    Ok(reply(&all))
}

/// A connection to `url` that takes `certificate`, as PEM, for its
/// server's, and no other.
pub(super) fn proven(
    certificate: &str,
    url: &str,
) -> rustls::StreamOwned<rustls::ClientConnection, TcpStream> {
    use rustls::pki_types::pem::PemObject as _;
    let mut taken = rustls::RootCertStore::empty();
    let certificate = rustls::pki_types::CertificateDer::from_pem_slice(certificate.as_bytes());
    taken.add(certificate.unwrap()).unwrap();
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(taken)
        .with_no_client_auth();
    let host = url.strip_prefix("https://").unwrap().split('/').next();
    let at: std::net::SocketAddr = host.unwrap().parse().unwrap();
    let client = rustls::ClientConnection::new(Arc::new(config), at.ip().into()).unwrap();
    rustls::StreamOwned::new(client, TcpStream::connect(at).unwrap())
}

/// `url` of what `cast` serves another Plays, over TLS with its
/// certificate.
pub(super) fn get_from(cast: &crate::Cast, url: &str) -> Reply {
    let certificate = cast.certificate_of(url).expect("served over TLS");
    try_get_proven(certificate, url).unwrap()
}

/// `url` with its last part replaced by `name`.
pub(super) fn sibling(url: &str, name: &str) -> String {
    format!("{}{name}", &url[..=url.rfind('/').unwrap()])
}

pub(super) struct Probed {
    codec: Id,
    pub(super) width: u32,
    pub(super) height: u32,
    /// Each packet's presentation time, in seconds, in the order read.
    pub(super) times: Vec<f64>,
    keys: Vec<bool>,
}

impl Probed {
    fn first(&self) -> f64 {
        self.times.iter().copied().fold(f64::INFINITY, f64::min)
    }
}

/// `bytes` in a file of their own, to read back.
pub(super) fn written(bytes: &[u8], extension: &str) -> PathBuf {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "stream-server-{}-{}.{extension}",
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::write(&path, bytes).unwrap();
    path
}

/// The video and sound streams of `bytes`, read as a file.
fn probe(bytes: &[u8], extension: &str) -> (Option<Probed>, Option<Probed>) {
    let path = written(bytes, extension);
    let mut input = ffmpeg_safe::input_file(&path).expect("the output opens");
    let mut streams: Vec<(usize, Type, Probed)> = input
        .streams()
        .map(|stream| {
            let parameters = stream.parameters();
            // SAFETY: the parameters belong to an open stream.
            let (width, height) = unsafe {
                let raw = &*parameters.as_ptr();
                (raw.width.max(0) as u32, raw.height.max(0) as u32)
            };
            (
                stream.index(),
                parameters.medium(),
                Probed {
                    codec: parameters.id(),
                    width,
                    height,
                    times: Vec::new(),
                    keys: Vec::new(),
                },
            )
        })
        .collect();
    let time_bases: Vec<f64> = input.streams().map(|s| f64::from(s.time_base())).collect();
    for (stream, packet) in input.packets() {
        let index = stream.index();
        if let Some((_, _, probed)) = streams.iter_mut().find(|(i, _, _)| *i == index)
            && let Some(pts) = packet.pts()
        {
            probed.times.push(pts as f64 * time_bases[index]);
            probed.keys.push(packet.is_key());
        }
    }
    drop(input);
    let _ = fs::remove_file(&path);
    let mut take = |kind: Type| {
        streams
            .iter()
            .position(|(_, medium, _)| *medium == kind)
            .map(|at| streams.remove(at).2)
    };
    let video = take(Type::Video);
    (video, take(Type::Audio))
}

/// Segment `number` as a device gets it (MP4 ones after the init segment),
/// read back: its video and its sound.
pub(super) fn fetch(url: &str, kind: Segments, number: usize) -> (Probed, Option<Probed>) {
    let name = format!("{number}.{}", crate::playlist::extension(kind));
    let segment = get(&sibling(url, &name));
    assert_eq!(segment.status, 200, "{name}");
    let (mut bytes, extension) = match kind {
        Segments::Fmp4 => (get(&sibling(url, "init.mp4")).body, "mp4"),
        Segments::Ts => {
            assert!(
                starts_with_tables(&segment.body),
                "{name} starts with PAT and PMT"
            );
            (Vec::new(), "ts")
        }
    };
    bytes.extend(segment.body);
    let (video, audio) = probe(&bytes, extension);
    (video.expect("video in the segment"), audio)
}

/// Whether MPEG-TS starts with the tables that say what is in it, before
/// any of its streams: the program association table, the program's map,
/// and (as FFmpeg writes it) the service description.
fn starts_with_tables(bytes: &[u8]) -> bool {
    let tables: Vec<u8> = bytes
        .chunks(188)
        .take(3)
        .filter_map(|packet| {
            // A payload starting a section, without an adaptation field: a
            // pointer, then the table's id.
            let starts = packet.len() == 188 && packet[0] == 0x47 && packet[1] & 0x40 != 0;
            let pointer = usize::from(*packet.get(4)?);
            starts.then(|| packet.get(5 + pointer).copied())?
        })
        .collect();
    [0x00, 0x02, 0x42].iter().all(|id| tables.contains(id))
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.05
}

/// A cast for the device at 127.0.0.2, and its URL as this computer,
/// which isn't it, reaches it.
fn cast_elsewhere(server: &mut Server) -> (crate::Cast, String) {
    let device = SocketAddr::from(([127, 0, 0, 2], 0));
    let elsewhere = server
        .add(
            CastRequest::new(Source::File(fixture("clip.mp4")), Profile::default()),
            device,
        )
        .expect("the fixture casts");
    let url = elsewhere.url().replace("127.0.0.2", "127.0.0.1");
    (elsewhere, url)
}

/// Served over IPv4 and IPv6 both, each cast to its own device alone.
#[test]
fn a_server_on_both_ip_versions_serves_devices_on_either() {
    let mut server = serving((Ipv6Addr::UNSPECIFIED, 0).into(), 1.0);
    let mut on = |device: SocketAddr| {
        server
            .add(
                CastRequest::new(Source::File(fixture("clip.mp4")), Profile::default()),
                device,
            )
            .unwrap()
            .url()
    };
    let over_ipv4 = on(LOCALHOST);
    let over_ipv6 = on((Ipv6Addr::LOCALHOST, 0).into());
    assert!(over_ipv4.starts_with("http://127.0.0.1:"), "{over_ipv4}");
    assert!(over_ipv6.starts_with("http://[::1]:"), "{over_ipv6}");
    assert_eq!(get(&over_ipv4).status, 200);
    assert_eq!(get(&over_ipv6).status, 200);
    // Asked for where the other's device reaches it.
    let at = |url: &str| url.split('/').nth(2).unwrap().to_owned();
    let (ipv4, ipv6) = (at(&over_ipv4), at(&over_ipv6));
    assert_eq!(
        get(&over_ipv4.replacen(&ipv4, &ipv6, 1)).status,
        404,
        "not to the other's device"
    );
    assert_eq!(get(&over_ipv6.replacen(&ipv6, &ipv4, 1)).status, 404);
}

#[test]
fn a_cast_is_served_only_to_its_device() {
    let mut server = server();
    let (_elsewhere, url) = cast_elsewhere(&mut server);
    // This computer, the device of a cast of its own, asks for the other.
    let here = cast(&mut server, "clip.mp4", Profile::default());
    assert_eq!(get(&here.url()).status, 200);
    assert_eq!(get(&url).status, 404);
}

/// A connection to `url`'s host asking for it, kept open.
fn asking(url: &str) -> TcpStream {
    let (host, path) = url
        .strip_prefix("http://")
        .unwrap()
        .split_once('/')
        .unwrap();
    let mut stream = TcpStream::connect(host).unwrap();
    let ask = format!("GET /{path} HTTP/1.1\r\nHost: {host}\r\n\r\n");
    // Closed already, it may not take this.
    let _ = stream.write_all(ask.as_bytes());
    stream
}

/// Whether the server closed `stream` without answering it, once it's
/// closed, however long that takes.
fn closed_unanswered(mut stream: TcpStream) -> bool {
    let mut answer = Vec::new();
    // Closed with what was asked unread, it may be reset: closed all the
    // same, what came before kept.
    let _ = stream.read_to_end(&mut answer);
    answer.is_empty()
}

/// Others on the network are closed on as they connect, unanswered: kept
/// open, they would take the places a device's connections need.
#[test]
fn others_on_the_network_take_none_of_the_connections() {
    let mut server = server();
    let (_elsewhere, url) = cast_elsewhere(&mut server);
    let others: Vec<_> = (0..=http::LIMITS.all).map(|_| asking(&url)).collect();
    for other in others {
        assert!(closed_unanswered(other));
    }
    let here = cast(&mut server, "clip.mp4", Profile::default());
    assert_eq!(get(&here.url()).status, 200);
}

#[test]
fn serves_a_file_as_it_is_with_ranges() {
    let mut server = server();
    let cast = cast(&mut server, "clip.mp4", Profile::default());
    assert_eq!(cast.plan().delivery, Delivery::File);
    assert_eq!(cast.plan().describe(), "as is");
    assert_eq!(cast.mime(), "video/mp4");
    assert!(cast.url().ends_with("/media.mp4"), "{}", cast.url());
    assert_eq!(
        cast.protocol_info(),
        "http-get:*:video/mp4:DLNA.ORG_OP=01;DLNA.ORG_CI=0;\
         DLNA.ORG_FLAGS=01700000000000000000000000000000"
    );
    let file = fs::read(fixture("clip.mp4")).unwrap();

    let whole = get(&cast.url());
    assert_eq!(whole.status, 200);
    assert_eq!(whole.body, file);
    assert_eq!(
        whole.header("Content-Length"),
        Some(file.len().to_string().as_str())
    );
    assert_eq!(whole.header("Accept-Ranges"), Some("bytes"));
    assert_eq!(whole.header("Content-Type"), Some("video/mp4"));
    assert_eq!(whole.header("Access-Control-Allow-Origin"), Some("*"));
    assert_eq!(whole.header("transferMode.dlna.org"), Some("Streaming"));
    assert!(
        whole
            .header("contentFeatures.dlna.org")
            .unwrap()
            .starts_with("DLNA.ORG_OP=01")
    );

    let part = request("GET", &cast.url(), &[("Range", "bytes=10-19")]);
    assert_eq!(part.status, 206);
    assert_eq!(part.body, file[10..20]);
    assert_eq!(
        part.header("Content-Range"),
        Some(format!("bytes 10-19/{}", file.len()).as_str())
    );
    let tail = request("GET", &cast.url(), &[("Range", "bytes=-5")]);
    assert_eq!(tail.body, file[file.len() - 5..]);
    let past = request("GET", &cast.url(), &[("Range", "bytes=999999-")]);
    assert_eq!(past.status, 416);
    assert_eq!(
        past.header("Content-Range"),
        Some(format!("bytes */{}", file.len()).as_str())
    );

    let head = request("HEAD", &cast.url(), &[]);
    assert_eq!(head.status, 200);
    assert!(head.body.is_empty());
    assert_eq!(
        head.header("Content-Length"),
        Some(file.len().to_string().as_str())
    );

    let inverted = request("GET", &cast.url(), &[("Range", "bytes=20-10")]);
    assert_eq!(inverted.status, 200, "a range that isn't one, ignored");
    assert_eq!(inverted.body, file);

    let options = request("OPTIONS", &cast.url(), &[]);
    assert_eq!(options.status, 204);
    assert_eq!(options.header("Content-Length"), None);
    assert!(
        options
            .header("Access-Control-Allow-Methods")
            .unwrap()
            .contains("GET")
    );

    // Nothing but what was cast.
    assert_eq!(get(&sibling(&cast.url(), "master.m3u8")).status, 404);
    let token = cast.url().split('/').nth(3).unwrap().to_owned();
    assert_eq!(token.len(), 32);
    let elsewhere = cast
        .url()
        .replace(&token, "0123456789abcdef0123456789abcdef");
    assert_eq!(get(&elsewhere).status, 404);
    assert_eq!(request("POST", &cast.url(), &[]).status, 405);
}

#[test]
fn keeps_a_connection_open_between_requests() {
    let mut server = server();
    let cast = cast(&mut server, "clip.mp4", Profile::default());
    let path = cast
        .url()
        .split_once("//")
        .unwrap()
        .1
        .split_once('/')
        .unwrap()
        .1
        .to_owned();
    let all = exchange(
        &cast.url(),
        &format!(
            "HEAD /{path} HTTP/1.1\r\nHost: x\r\n\r\nGET /{path} HTTP/1.1\r\nHost: x\r\n\
             Range: bytes=0-3\r\nConnection: close\r\n\r\n"
        ),
    );
    let text = String::from_utf8_lossy(&all);
    assert!(text.starts_with("HTTP/1.1 200 OK\r\n"), "{text}");
    assert!(text.contains("HTTP/1.1 206 Partial Content\r\n"), "{text}");
}

#[test]
fn stops_serving_a_cast_once_removed() {
    let mut server = server();
    let removed = cast(&mut server, "clip.mp4", Profile::default());
    let kept = cast(&mut server, "tone.m4a", Profile::default());
    server.remove(&removed);
    assert_eq!(server.casts().len(), 1);
    // Its device, casting something else, finds nothing there.
    assert_eq!(get(&removed.url()).status, 404);
    // Casting nothing, nothing listens for it.
    server.remove(&kept);
    assert!(server.casts().is_empty());
    let host = kept.url().strip_prefix("http://").unwrap().to_owned();
    let at = host.split_once('/').unwrap().0.parse().unwrap();
    assert!(nothing_listens_at(at));
}

#[test]
fn plans_the_least_work_that_plays() {
    let mut server = server();
    let mkv = cast(&mut server, "clip-ip.mkv", Profile::default());
    assert_eq!(mkv.plan().delivery, Delivery::Hls(Segments::Ts));
    assert_eq!(mkv.plan().describe(), "repackaged");
    assert_eq!(mkv.mime(), "application/vnd.apple.mpegurl");
    assert!(mkv.url().ends_with("/master.m3u8"));

    let tone = cast(&mut server, "tone.m4a", Profile::default());
    assert_eq!(tone.plan().describe(), "as is");
    assert_eq!(tone.mime(), "audio/mp4");
    assert!(tone.plan().video.is_none());

    // A device without AAC gets the sound as AC-3, the video as it is.
    let ac3 = Profile {
        audio: vec![AudioCodec::Ac3],
        ..Profile::default()
    };
    let sound = cast(&mut server, "clip.mp4", ac3);
    assert_eq!(sound.plan().delivery, Delivery::Hls(Segments::Ts));
    assert!(matches!(sound.plan().video, Some(VideoPlan::Copy { .. })));
    assert!(matches!(
        sound.plan().audio,
        Some(AudioPlan::Encode {
            to: AudioCodec::Ac3,
            channels: 1,
            sample_rate: 48_000,
            ..
        })
    ));
    assert_eq!(
        sound.plan().describe(),
        "repackaged, sound re-encoded to AC-3"
    );

    // Without sound, when asked.
    let quiet = server
        .add(
            CastRequest {
                audio: Pick::Off,
                ..CastRequest::new(Source::File(fixture("clip.mp4")), Profile::default())
            },
            LOCALHOST,
        )
        .unwrap();
    assert!(quiet.plan().audio.is_none());
    assert_eq!(quiet.plan().delivery, Delivery::Hls(Segments::Ts));

    // A device without H.264 needs a hardware encoder: re-encoded where
    // one for HEVC opens here, refused where none does.
    let hevc = Profile {
        video: vec![VideoCodec::Hevc],
        ..Profile::default()
    };
    let result = server.add(
        CastRequest::new(Source::File(fixture("clip.mp4")), hevc),
        LOCALHOST,
    );
    match crate::Encoders::default().video(VideoCodec::Hevc, 1280, 720, false) {
        Some(here) => {
            let cast = result.expect("the encoder here encodes HEVC");
            assert!(matches!(
                cast.plan().video,
                Some(VideoPlan::Encode {
                    to: VideoCodec::Hevc,
                    encoder,
                    ..
                }) if encoder == here
            ));
            assert_eq!(cast.plan().describe(), "re-encoded to HEVC");
        }
        None => assert!(matches!(result, Err(Error::NoEncoder)), "{result:?}"),
    }

    let nothing = Profile {
        hls: None,
        ..Profile::default()
    };
    assert!(matches!(
        server.add(
            CastRequest::new(Source::File(fixture("clip-ip.mkv")), nothing),
            LOCALHOST
        ),
        Err(Error::Unsupported(_))
    ));
}

/// The segments a media playlist lists.
fn segment_names(playlist: &str) -> Vec<String> {
    playlist
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
        .collect()
}

#[test]
fn makes_hls_of_mpeg_ts_segments() {
    let mut server = server();
    let cast = cast(&mut server, "clip-ip.mkv", Profile::default());
    let master = get(&cast.url());
    assert_eq!(master.status, 200);
    assert_eq!(
        master.header("Content-Type"),
        Some("application/vnd.apple.mpegurl")
    );
    let master = master.text();
    assert!(master.contains("#EXT-X-STREAM-INF:BANDWIDTH="), "{master}");
    assert!(master.contains("CODECS=\"avc1.") && master.contains("RESOLUTION=160x120"));
    assert!(!master.contains("SUBTITLES"));

    let playlist = get(&sibling(&cast.url(), "video.m3u8")).text();
    assert!(
        playlist.contains("#EXT-X-PLAYLIST-TYPE:VOD") && playlist.ends_with("#EXT-X-ENDLIST\n")
    );
    assert!(
        playlist.contains("#EXTINF:1.000,\n0.ts\n#EXTINF:1.000,\n1.ts\n"),
        "{playlist}"
    );

    let mut all = Vec::new();
    for (number, name) in segment_names(&playlist).iter().enumerate() {
        let segment = get(&sibling(&cast.url(), name));
        assert_eq!(segment.status, 200, "{name}");
        assert_eq!(segment.header("Content-Type"), Some("video/mp2t"));
        assert!(
            starts_with_tables(&segment.body),
            "{name} starts with PAT and PMT"
        );
        let (video, audio) = probe(&segment.body, "ts");
        let video = video.expect("video in every segment");
        assert!(audio.is_none());
        assert_eq!(
            (video.codec, video.width, video.height),
            (Id::H264, 160, 120)
        );
        assert_eq!(video.times.len(), 25, "{name}");
        assert!(video.keys[0], "{name} starts with a keyframe");
        // Later by the muxer's offset: ten seconds.
        assert!(
            close(video.first(), 10.0 + number as f64),
            "{name}: {}",
            video.first()
        );
        all.extend(segment.body);
    }
    let (video, _) = probe(&all, "ts");
    assert_eq!(video.unwrap().times.len(), 50);
    assert_eq!(get(&sibling(&cast.url(), "2.ts")).status, 404);
}

#[test]
fn makes_hls_of_fragmented_mp4() {
    let mut server = server();
    let cast = cast(&mut server, "clip.mp4", hls(Segments::Fmp4));
    assert_eq!(cast.plan().describe(), "repackaged");
    let master = get(&cast.url()).text();
    assert!(
        master.contains("CODECS=\"avc1.") && master.contains(",mp4a.40.2\""),
        "{master}"
    );
    let playlist = get(&sibling(&cast.url(), "video.m3u8")).text();
    assert!(playlist.contains("#EXT-X-MAP:URI=\"init.mp4\""));
    let names = segment_names(&playlist);
    assert_eq!(names, ["0.m4s", "1.m4s"]);

    let init = get(&sibling(&cast.url(), "init.mp4"));
    assert_eq!(init.status, 200);
    assert_eq!(&init.body[4..8], b"ftyp");
    let mut all = init.body.clone();
    let mut frames = 0;
    let mut sound = 0.0;
    for name in &names {
        let segment = get(&sibling(&cast.url(), name));
        assert_eq!(&segment.body[4..8], b"moof", "{name} is a fragment");
        let mut alone = init.body.clone();
        alone.extend(&segment.body);
        let (video, audio) = probe(&alone, "mp4");
        let (video, audio) = (video.unwrap(), audio.unwrap());
        assert_eq!(video.codec, Id::H264);
        assert_eq!(audio.codec, Id::AAC);
        assert!(video.keys[0], "{name} starts with a keyframe");
        frames += video.times.len();
        sound += audio.times.len() as f64 * 1024.0 / 48_000.0;
        all.extend(segment.body);
    }
    assert_eq!(frames, 50);
    assert!((sound - 2.0).abs() < 0.1, "{sound} s of sound");
    let (video, audio) = probe(&all, "mp4");
    let video = video.unwrap();
    assert!(close(video.first(), 10.0), "{}", video.first());
    assert!(audio.unwrap().first() >= 9.9);
}

/// AC-3 and E-AC-3, most films' sound, go into MP4 segments as they are;
/// the init segment says what is in them, which only a packet tells.
#[test]
fn makes_hls_of_fragmented_mp4_with_ac3_and_eac3_sound() {
    let mut server = server();
    let surround = Profile {
        audio: vec![AudioCodec::Aac, AudioCodec::Ac3, AudioCodec::Eac3],
        max_channels: 8,
        ..hls(Segments::Fmp4)
    };
    for (name, codec, id, sample_entry) in [
        ("clip-sound-ac3.mkv", "ac-3", Id::AC3, b"dac3"),
        ("clip-sound-eac3.mkv", "ec-3", Id::EAC3, b"dec3"),
    ] {
        let cast = cast(&mut server, name, surround.clone());
        assert_eq!(cast.plan().describe(), "repackaged", "{name}");
        let master = get(&cast.url()).text();
        assert!(master.contains(&format!(",{codec}\"")), "{master}");
        let init = get(&sibling(&cast.url(), "init.mp4"));
        assert_eq!(init.status, 200, "{name}'s init segment");
        assert_eq!(&init.body[4..8], b"ftyp");
        assert!(
            init.body.windows(4).any(|bytes| bytes == sample_entry),
            "{name}'s init segment says what its sound is"
        );
        assert!(
            !init.body.windows(4).any(|bytes| bytes == b"moof"),
            "{name}'s init segment has no fragment in it"
        );
        for number in 0..2 {
            let segment = get(&sibling(&cast.url(), &format!("{number}.m4s")));
            assert_eq!(
                &segment.body[4..8],
                b"moof",
                "{name}: {number} is a fragment"
            );
            let (video, audio) = fetch(&cast.url(), Segments::Fmp4, number);
            assert_eq!(video.codec, Id::H264);
            assert!(video.keys[0], "{name}: {number} starts with a keyframe");
            let audio = audio.expect("sound");
            assert_eq!(audio.codec, id, "{name}");
            assert!(!audio.times.is_empty(), "{name}: sound in {number}");
        }
    }
}

#[test]
fn seeks_into_the_middle() {
    for kind in [Segments::Ts, Segments::Fmp4] {
        // Asked for first, the second segment is made by a job starting
        // there; it holds what the one made from the start does.
        let (expected_video, expected_audio) = {
            let mut server = server();
            let cast = cast(&mut server, "clip.mp4", hls(kind));
            fetch(&cast.url(), kind, 0);
            fetch(&cast.url(), kind, 1)
        };
        let mut server = server();
        let cast = cast(&mut server, "clip.mp4", hls(kind));
        let (video, audio) = fetch(&cast.url(), kind, 1);
        let audio = audio.unwrap();
        assert!(video.keys[0], "{kind:?}");
        assert!(close(video.first(), 11.0), "{kind:?}: {}", video.first());
        assert_eq!(video.times, expected_video.times, "{kind:?}");
        assert_eq!(audio.times, expected_audio.unwrap().times, "{kind:?}");
        // And back to the start, by another job.
        let (video, _) = fetch(&cast.url(), kind, 0);
        assert!(close(video.first(), 10.0), "{kind:?}");
    }
}

#[test]
fn re_encodes_sound_the_device_lacks() {
    let mut server = server();
    let profile = Profile {
        audio: vec![AudioCodec::Ac3],
        ..Profile::default()
    };
    let cast = cast(&mut server, "clip.mp4", profile);
    let master = get(&cast.url()).text();
    assert!(master.contains(",ac-3\""), "{master}");
    let mut all = Vec::new();
    for name in ["0.ts", "1.ts"] {
        let segment = get(&sibling(&cast.url(), name));
        assert_eq!(segment.status, 200);
        all.extend(segment.body);
    }
    let (video, audio) = probe(&all, "ts");
    assert_eq!(video.unwrap().times.len(), 50);
    let audio = audio.unwrap();
    assert_eq!(audio.codec, Id::AC3);
    // AC-3 frames are 1536 samples.
    let seconds = audio.times.len() as f64 * 1536.0 / 48_000.0;
    assert!((seconds - 2.0).abs() < 0.1, "{seconds} s of sound");
    assert!(audio.first() >= 9.9, "{}", audio.first());
}

/// A gap in the source's sound stays a gap when the sound is re-encoded:
/// the sound after it plays with the picture it went with, not early, the
/// same whichever job makes its segment. A job from the start puts in that
/// segment, too, what it made after cutting the one before: the sound's
/// last frames, which the encoder held, and the silence over the gap, from
/// where that segment's sound stops.
#[test]
fn re_encoded_sound_keeps_to_the_picture_over_a_gap_in_it() {
    // AAC frames are 1024 samples.
    let frame = 1024.0 / 48_000.0;
    // When a segment's sound from `start` on starts and ends.
    let span = |audio: &Probed, start: f64| {
        let times = audio
            .times
            .iter()
            .copied()
            .filter(|&time| time > start - frame);
        let first = times.clone().fold(f64::INFINITY, f64::min);
        (first, times.fold(f64::NEG_INFINITY, f64::max) + frame)
    };
    let gap = |server: &mut Server| cast(server, "clip-sound-gap.mkv", hls(Segments::Ts));

    let mut whole = server();
    let cast = gap(&mut whole);
    assert!(
        matches!(
            cast.plan().audio,
            Some(AudioPlan::Encode {
                to: AudioCodec::Aac,
                ..
            })
        ),
        "{:?}",
        cast.plan()
    );
    let first = fetch(&cast.url(), Segments::Ts, 0).1.expect("sound");
    let (from, stops) = span(&first, 10.0);
    assert!(close(from, 10.0), "the sound starts at {from}");
    // The sound goes on at 1 s, with the second segment, to its end.
    let second = fetch(&cast.url(), Segments::Ts, 1).1.expect("sound");
    let (from, to) = span(&second, 11.0);
    assert!(
        close(from, 11.0) && close(to, 12.0),
        "sound from {from} to {to}"
    );
    let late = second.first();
    assert!(
        close(late, stops),
        "from {late}, where the first stops: {stops}"
    );

    let mut middle = server();
    let again = fetch(&gap(&mut middle).url(), Segments::Ts, 1)
        .1
        .expect("sound");
    let (again, until) = span(&again, 11.0);
    assert!(
        close(again, from) && close(until, to),
        "sound from {again} to {until}"
    );
}

/// FFmpeg hands colors over as C enums, and a file can hold numbers they
/// have no names for: those are read as unknown, never as a Rust enum.
#[test]
fn reads_colors_ffmpeg_has_no_names_for_as_unknown() {
    use ffi::AVColorPrimaries::AVCOL_PRI_BT2020;
    use ffi::AVColorSpace::AVCOL_SPC_BT2020_NCL;
    use ffi::AVColorTransferCharacteristic::AVCOL_TRC_SMPTE2084;

    let source = Source::File(fixture("clip-odd-colors.mkv"));
    let input = crate::media::Opener::default()
        .open(&source, Arc::default())
        .expect("the fixture opens");
    let stream = input.streams().best(Type::Video).expect("a picture");
    let colors = Colors::of(&stream.parameters());
    assert_eq!(
        (colors.primaries, colors.transfer, colors.space),
        (None, None, None)
    );
    let media = MediaInfo::read(&input, "clip-odd-colors.mkv");
    let video = media.video(stream.index()).expect("a picture");
    assert_eq!((video.bit_depth, video.hdr), (10, None));

    // Ones it names are kept.
    let mut parameters = ffmpeg::codec::Parameters::new();
    // SAFETY: the parameters are FFmpeg's own, and these are values it names.
    unsafe {
        let raw = parameters.as_mut_ptr();
        (*raw).color_primaries = AVCOL_PRI_BT2020;
        (*raw).color_trc = AVCOL_TRC_SMPTE2084;
        (*raw).color_space = AVCOL_SPC_BT2020_NCL;
    }
    let colors = Colors::of(&parameters);
    assert_eq!(
        (colors.primaries, colors.transfer, colors.space),
        (
            Some(AVCOL_PRI_BT2020),
            Some(AVCOL_TRC_SMPTE2084),
            Some(AVCOL_SPC_BT2020_NCL)
        )
    );
}

/// A read failing partway through a file, as a network share's might: the
/// segments past it aren't served empty, and are read again when asked for.
#[test]
fn a_read_failing_partway_through_a_file_is_tried_again() {
    let dir = std::env::temp_dir().join("stream-server-tests");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("read-fails.mkv");
    fs::copy(fixture("clip-ip.mkv"), &path).unwrap();
    // Ten frames into the first segment.
    let location = path.to_string_lossy().into_owned();
    crate::job::BREAKS.lock().unwrap().push((location, 10));
    let mut server = server();
    let cast = server
        .add(
            CastRequest::new(Source::File(path), hls(Segments::Ts)),
            LOCALHOST,
        )
        .expect("the file casts");
    // The job asked for it failed, so the request does.
    assert_eq!(get(&sibling(&cast.url(), "0.ts")).status, 500);
    // The next is made by a job of its own, whole; so is the first, asked
    // for again.
    let (second, _) = fetch(&cast.url(), Segments::Ts, 1);
    assert_eq!(second.times.len(), 25);
    assert!(close(second.first(), 11.0), "{}", second.first());
    let (first, _) = fetch(&cast.url(), Segments::Ts, 0);
    assert_eq!(first.times.len(), 25);
}

#[test]
fn streams_mpeg_ts_from_where_asked() {
    let mut server = server();
    let profile = Profile {
        files: Vec::new(),
        hls: None,
        stream: true,
        ..Profile::default()
    };
    let cast = cast(&mut server, "clip.mp4", profile);
    assert_eq!(cast.plan().delivery, Delivery::Stream);
    assert_eq!(cast.mime(), "video/mp2t");
    assert!(cast.url().ends_with("/stream.ts"));
    assert!(
        cast.protocol_info()
            .contains("DLNA.ORG_OP=10;DLNA.ORG_CI=1")
    );

    let whole = get(&cast.url());
    assert_eq!(whole.status, 200);
    assert_eq!(whole.header("Content-Length"), None);
    assert_eq!(whole.header("Connection"), Some("close"));
    let (video, audio) = probe(&whole.body, "ts");
    let (video, audio) = (video.unwrap(), audio.unwrap());
    assert_eq!(video.times.len(), 50);
    assert_eq!(audio.codec, Id::AAC);
    assert!(close(video.first(), 10.0));

    let later = request(
        "GET",
        &cast.url(),
        &[("TimeSeekRange.dlna.org", "npt=1.0-")],
    );
    assert_eq!(
        later.header("TimeSeekRange.dlna.org"),
        Some("npt=1.000-2.000/2.000")
    );
    let (video, audio) = probe(&later.body, "ts");
    let video = video.unwrap();
    assert!(video.keys[0]);
    assert!(close(video.first(), 11.0), "{}", video.first());
    assert_eq!(video.times.len(), 25);
    assert!(audio.unwrap().first() >= 10.95);

    let query = get(&format!("{}?start=1", cast.url()));
    let (video, _) = probe(&query.body, "ts");
    assert!(close(video.unwrap().first(), 11.0));

    let head = request("HEAD", &cast.url(), &[]);
    assert_eq!(head.status, 200);
    assert!(head.body.is_empty());
}

#[test]
fn streams_a_videos_sound_alone_to_a_speaker_taking_only_files() {
    let mut server = server();
    // Devialet's take AAC and FLAC; Sonos's FLAC and no AAC.
    let speaker = Profile {
        files: vec![Container::Aac, Container::Flac],
        hls: None,
        sound_stream: vec![Container::Aac, Container::Flac],
        audio: vec![AudioCodec::Aac, AudioCodec::Flac],
        ..Profile::default()
    };
    let flac_only = Profile {
        files: vec![Container::Flac],
        sound_stream: vec![Container::Flac],
        ..speaker.clone()
    };
    let mut played = |name: &str, video, profile: Profile| {
        let mut request = CastRequest::new(Source::File(fixture(name)), profile);
        request.video = video;
        server.add(request, LOCALHOST)
    };

    // AAC goes as it is, with ADTS headers.
    let cast = played("clip.mp4", Pick::Off, speaker.clone()).unwrap();
    assert_eq!(cast.plan().delivery, Delivery::Sound(Container::Aac));
    assert_eq!(cast.plan().video, None);
    assert!(matches!(cast.plan().audio, Some(AudioPlan::Copy { .. })));
    assert_eq!(cast.mime(), "audio/aac");
    assert!(cast.url().ends_with("/sound.aac"));
    assert!(
        cast.protocol_info()
            .contains("DLNA.ORG_OP=10;DLNA.ORG_CI=1")
    );
    let whole = get(&cast.url());
    assert_eq!(whole.status, 200);
    assert_eq!(whole.header("Content-Type"), Some("audio/aac"));
    assert_eq!(whole.header("Content-Length"), None);
    assert!(
        whole.body[0] == 0xFF && whole.body[1] & 0xF0 == 0xF0,
        "it starts with an ADTS header"
    );
    let (video, audio) = probe(&whole.body, "aac");
    assert!(video.is_none());
    let audio = audio.unwrap();
    assert_eq!(audio.codec, Id::AAC);
    let all = audio.times.len();
    // Two seconds of 1024-sample frames at 48 kHz.
    assert!((90..=97).contains(&all), "{all} frames");

    // From a DLNA time seek, the second half.
    let later = request(
        "GET",
        &cast.url(),
        &[("TimeSeekRange.dlna.org", "npt=1.0-")],
    );
    assert_eq!(
        later.header("TimeSeekRange.dlna.org"),
        Some("npt=1.000-2.000/2.000")
    );
    let half = probe(&later.body, "aac").1.unwrap().times.len();
    assert!(half.abs_diff(all / 2) <= 3, "{half} of {all} frames");

    // Other sound is re-encoded, to the first it takes.
    let cast = played("clip-opus.mkv", Pick::Off, speaker.clone()).unwrap();
    assert!(matches!(
        cast.plan().audio,
        Some(AudioPlan::Encode {
            to: AudioCodec::Aac,
            ..
        })
    ));
    let (_, audio) = probe(&get(&cast.url()).body, "aac");
    let audio = audio.unwrap();
    assert_eq!(audio.codec, Id::AAC);
    assert!(audio.times.len() >= 90, "{} frames", audio.times.len());

    // To FLAC for one that takes no AAC, the whole of it.
    let cast = played("clip.mp4", Pick::Off, flac_only.clone()).unwrap();
    assert_eq!(cast.plan().delivery, Delivery::Sound(Container::Flac));
    assert_eq!(cast.mime(), "audio/flac");
    assert!(cast.url().ends_with("/sound.flac"));
    let body = get(&cast.url()).body;
    assert_eq!(&body[..4], b"fLaC");
    let (_, audio) = probe(&body, "flac");
    let audio = audio.unwrap();
    assert_eq!(audio.codec, Id::FLAC);
    assert!(
        *audio.times.last().unwrap() > 1.8,
        "to the end: {:?}",
        audio.times.last()
    );

    // The picture and the sound together don't go this way, nor does the
    // sound to a speaker that doesn't take a stream of it.
    assert!(matches!(
        played("clip.mp4", Pick::Best, speaker.clone()),
        Err(Error::Unsupported(_))
    ));
    let files_only = Profile {
        sound_stream: Vec::new(),
        ..speaker
    };
    assert!(matches!(
        played("clip.mp4", Pick::Off, files_only),
        Err(Error::Unsupported(_))
    ));
}

/// A speaker that takes no sound without its length, and WAV made for it.
fn takes_wav() -> Profile {
    Profile {
        files: vec![Container::Mp3],
        hls: None,
        sound_stream: vec![Container::Wav],
        audio: vec![AudioCodec::Mp3, AudioCodec::Pcm],
        ..Profile::default()
    }
}

/// `name`'s sound alone to a speaker taking a WAV made of it.
fn sound_in_wav(server: &mut Server, name: &str) -> crate::Cast {
    sound_with(server, name, Effects::default())
}

/// The same with `effects`, the sound a quiet one.
fn sound_with(server: &mut Server, name: &str, effects: Effects) -> crate::Cast {
    let mut request = CastRequest::new(Source::File(fixture(name)), takes_wav());
    request.video = Pick::Off;
    request.effects = effects;
    request.loudness = Some(-24.0);
    server.add(request, LOCALHOST).expect("the sound casts")
}

/// Bytes `from` to `to` of what's at `url`.
fn range(url: &str, from: usize, to: usize) -> Reply {
    let range = format!("bytes={from}-{}", to - 1);
    request("GET", url, &[("Range", &range)])
}

/// The samples of 16-bit sound.
fn samples(bytes: &[u8]) -> Vec<i16> {
    let (pairs, _) = bytes.as_chunks();
    pairs.iter().map(|pair| i16::from_le_bytes(*pair)).collect()
}

/// How loud `samples` are, on average.
fn loudness(samples: &[i16]) -> f64 {
    let sum: f64 = samples.iter().map(|s| f64::from(*s).powi(2)).sum();
    (sum / samples.len().max(1) as f64).sqrt()
}

#[test]
fn serves_sound_as_a_wav_that_says_how_long_it_is() {
    let mut server = server();
    let cast = sound_in_wav(&mut server, "tune.flac");
    assert_eq!(cast.plan().delivery, Delivery::Sound(Container::Wav));
    assert!(!cast.plan().delivery.starts_at_url());
    assert!(cast.url().ends_with("/sound.wav"));
    assert_eq!(cast.mime(), "audio/wav");
    let features = "DLNA.ORG_OP=01;DLNA.ORG_CI=1";
    assert!(cast.protocol_info().contains(features));

    // 0.3 s of 24 bits at 96 kHz, as the FLAC is.
    let data = 28_800 * 3;
    let whole = get(&cast.url());
    assert_eq!(whole.status, 200);
    assert_eq!(whole.header("Content-Type"), Some("audio/wav"));
    assert_eq!(whole.header("Accept-Ranges"), Some("bytes"));
    let length = (68 + data).to_string();
    assert_eq!(whole.header("Content-Length"), Some(length.as_str()));
    assert_eq!(whole.body.len(), 68 + data);
    let (_, audio) = probe(&whole.body, "wav");
    assert_eq!(audio.unwrap().codec, Id::PCM_S24LE);
    assert!(whole.body[68..].iter().any(|byte| *byte != 0), "sound");

    let head = request("HEAD", &cast.url(), &[]);
    assert_eq!(head.status, 200);
    assert_eq!(head.header("Content-Length"), Some(length.as_str()));
    assert!(head.body.is_empty());
    assert_eq!(get(&sibling(&cast.url(), "sound.flac")).status, 404);
}

/// Bytes from anywhere are those the whole has there, wherever a sample
/// or the header is cut.
#[test]
fn a_wav_is_the_same_from_any_of_its_bytes() {
    let mut server = server();
    let cast = sound_in_wav(&mut server, "tune.flac");
    let whole = get(&cast.url()).body;
    let end = whole.len();
    for (from, to) in [
        (0, 2),
        (10, 68),
        (60, 100),
        (69, 5_000),
        (40_001, 80_002),
        // Past the quarter second it's decoded from before.
        (end - 7_000, end),
        (end - 1, end),
    ] {
        let part = range(&cast.url(), from, to);
        assert_eq!(part.status, 206, "{from} to {to}");
        let said = format!("bytes {from}-{}/{end}", to - 1);
        assert_eq!(part.header("Content-Range"), Some(said.as_str()));
        assert!(part.body == whole[from..to], "{from} to {to} differ");
    }
    let open = request("GET", &cast.url(), &[("Range", "bytes=50000-")]);
    assert!(open.body == whole[50_000..]);
    let past = format!("bytes={end}-");
    let past = request("GET", &cast.url(), &[("Range", &past)]);
    assert_eq!(past.status, 416);
}

/// Sound that lost some, whose every frame is made of the one before,
/// comes from the middle as it does from the start.
#[test]
fn a_wav_of_compressed_sound_goes_on_the_same_from_the_middle() {
    let mut server = server();
    let cast = sound_in_wav(&mut server, "clip.mp4");
    let whole = get(&cast.url()).body;
    // Two seconds of 16 bits at 48 kHz, on one channel.
    assert_eq!(whole.len(), 44 + 2 * 96_000);
    let from = 44 + 96_000 + 1_234;
    let part = range(&cast.url(), from, whole.len()).body;
    let (part, whole) = (samples(&part), samples(&whole[from..]));
    assert!(loudness(&whole) > 100.0, "the tone");
    let furthest = part.iter().zip(&whole).map(|(a, b)| a.abs_diff(*b)).max();
    // The noise it's coded with differs; a sample out of place, by 250.
    assert!(furthest.unwrap() < 32, "off by {furthest:?}");
    assert_eq!(part.len(), whole.len());
}

/// Each sample is as much louder as the file is quieter than others, and the
/// sound is as long.
#[test]
fn a_wav_of_quiet_sound_is_as_loud_as_others() {
    let mut server = server();
    let as_loud = Effects {
        same_loudness: true,
        ..Effects::default()
    };
    let mut body = |effects| get(&sound_with(&mut server, "clip.mp4", effects).url()).body;
    let (plain, louder) = (body(Effects::default()), body(as_loud));
    assert_eq!(plain.len(), louder.len());
    assert_eq!(plain[..44], louder[..44], "the header");
    let (plain, louder) = (samples(&plain[44..]), samples(&louder[44..]));
    assert!(loudness(&plain) > 100.0, "the tone");
    let gain = f64::from(effects::loudness_gain(-24.0));
    for (at, (plain, louder)) in plain.iter().zip(&louder).enumerate() {
        let expected = f64::from(*plain) * gain;
        // Both are rounded.
        assert!(
            (f64::from(*louder) - expected).abs() <= 2.0 * gain,
            "{louder} for {expected} at {at}"
        );
    }
}

/// Night mode goes by the sound before, also where a device asks for the
/// middle.
#[test]
fn a_wav_with_effects_goes_on_the_same_from_the_middle() {
    let mut server = server();
    let night_mode = Effects {
        night_mode: true,
        ..Effects::default()
    };
    let cast = sound_with(&mut server, "clip.mp4", night_mode);
    assert!(cast.plan().effects.is_some());
    let whole = get(&cast.url()).body;
    assert_eq!(whole.len(), 44 + 2 * 96_000);
    let from = 44 + 96_000 + 1_234;
    let part = range(&cast.url(), from, whole.len()).body;
    let (part, whole) = (samples(&part), samples(&whole[from..]));
    assert_eq!(part.len(), whole.len());
    let furthest = part.iter().zip(&whole).map(|(a, b)| a.abs_diff(*b)).max();
    let peak = whole.iter().map(|sample| sample.unsigned_abs()).max();
    assert!(
        furthest.unwrap() < peak.unwrap() / 50,
        "off by {furthest:?} of {peak:?}"
    );
}

/// A gap in the sound is silence as long, and what's after it at its time.
#[test]
fn a_wav_keeps_the_sound_in_its_places() {
    let mut server = server();
    let cast = sound_in_wav(&mut server, "clip-sound-gap.mkv");
    let whole = samples(&get(&cast.url()).body[44..]);
    // 2.008 s at 48 kHz, though the sound itself ends before.
    assert_eq!(whole.len(), 96_384);
    let times: Vec<f64> = whole.chunks(480).map(loudness).collect();
    // The tone stops at 0.62 s and is back at 1.01, a cut in each.
    assert!(times[..61].iter().all(|loud| *loud > 2_000.0));
    assert!(times[62..101].iter().all(|loud| *loud < 1.0));
    assert!(times[102..200].iter().all(|loud| *loud > 2_000.0));
}

#[test]
fn sound_with_no_end_goes_in_no_wav() {
    let mut server = server();
    let source = Source::Stream {
        url: streamed("clip-sound-ac3.mkv"),
        certificate: None,
        live: true,
    };
    let mut request = CastRequest::new(source, takes_wav());
    request.video = Pick::Off;
    let refused = server.add(request, LOCALHOST);
    assert!(matches!(refused, Err(Error::Unsupported(_))), "{refused:?}");
}

#[test]
fn serves_a_live_stream_as_it_comes() {
    let mut server = server();
    let source = Source::Stream {
        url: streamed("clip-ip.mkv"),
        certificate: None,
        live: true,
    };
    let cast = server
        .add(CastRequest::new(source, Profile::default()), LOCALHOST)
        .unwrap();
    assert_eq!(cast.plan().delivery, Delivery::Hls(Segments::Ts));
    let playlist = get(&sibling(&cast.url(), "video.m3u8")).text();
    assert!(playlist.contains("#EXT-X-MEDIA-SEQUENCE:0"), "{playlist}");
    assert!(!playlist.contains("#EXT-X-PLAYLIST-TYPE"));
    let target = crate::playlist::live_target(1.0);
    let said = format!("#EXT-X-TARGETDURATION:{target}\n");
    assert!(playlist.contains(&said), "{playlist}");
    let names = segment_names(&playlist);
    assert_eq!(names, ["0.ts", "1.ts"]);
    for (number, name) in names.iter().enumerate() {
        let (video, _) = probe(&get(&sibling(&cast.url(), name)).body, "ts");
        let video = video.unwrap();
        assert!(video.keys[0]);
        assert!(close(video.first(), 10.0 + number as f64));
    }
    assert_eq!(get(&sibling(&cast.url(), "7.ts")).status, 500);
}

/// A live stream to a device taking MP4 segments, its sound AC-3: the
/// init segment comes with the first segment made.
#[test]
fn serves_a_live_stream_in_fragmented_mp4() {
    let mut server = server();
    let source = Source::Stream {
        url: streamed("clip-sound-ac3.mkv"),
        certificate: None,
        live: true,
    };
    let surround = Profile {
        audio: vec![AudioCodec::Ac3],
        max_channels: 8,
        ..hls(Segments::Fmp4)
    };
    let cast = server
        .add(CastRequest::new(source, surround), LOCALHOST)
        .unwrap();
    assert_eq!(cast.plan().delivery, Delivery::Hls(Segments::Fmp4));
    let playlist = get(&sibling(&cast.url(), "video.m3u8")).text();
    assert!(
        playlist.contains("#EXT-X-MAP:URI=\"init.mp4\""),
        "{playlist}"
    );
    let names = segment_names(&playlist);
    assert_eq!(names, ["0.m4s", "1.m4s"]);
    let init = get(&sibling(&cast.url(), "init.mp4"));
    assert_eq!(init.status, 200);
    assert!(init.body.windows(4).any(|bytes| bytes == b"dac3"));
    for (number, name) in names.iter().enumerate() {
        let segment = get(&sibling(&cast.url(), name));
        assert_eq!(&segment.body[4..8], b"moof", "{name} is a fragment");
        let mut bytes = init.body.clone();
        bytes.extend(segment.body);
        let (video, audio) = probe(&bytes, "mp4");
        let video = video.unwrap();
        assert!(video.keys[0], "{name} starts with a keyframe");
        assert!(close(video.first(), 10.0 + number as f64), "{name}");
        assert_eq!(audio.unwrap().codec, Id::AC3, "{name}");
    }
}

#[test]
fn serves_a_file_that_never_says_how_long_it_is_as_the_device_plays_it() {
    let mut server = server();
    let cast = cast(&mut server, "clip-no-duration.mkv", hls(Segments::Ts));
    let playlist = sibling(&cast.url(), "video.m3u8");
    assert!(get(&playlist).text().contains("#EXT-X-MEDIA-SEQUENCE:0"));
    // A device slow to ask for the first segment finds the file still
    // waiting at its start, not played through without it: three made,
    // however long they take, then no more till it asks.
    let live = cast.live().expect("live, as it never says how long it is");
    assert_eq!(live.until_holding(), Some(3));
    let listed = get(&playlist).text();
    assert_eq!(segment_names(&listed), ["0.ts", "1.ts", "2.ts"], "{listed}");
    for number in 0..12 {
        let segment = get(&sibling(&cast.url(), &format!("{number}.ts")));
        assert_eq!(segment.status, 200, "segment {number}");
        let (video, _) = probe(&segment.body, "ts");
        assert!(close(video.unwrap().first(), 10.0 + f64::from(number)));
    }
    // Its last segment is served before its job ends, and the playlist
    // ends once the job does.
    assert_eq!(live.until_holding(), None, "ended past its last segment");
    assert!(get(&playlist).text().ends_with("#EXT-X-ENDLIST\n"));
    assert_eq!(get(&sibling(&cast.url(), "12.ts")).status, 500);
}

const VTT: &str = "WEBVTT\n\n00:00:00.200 --> 00:00:01.000\nFirst\n\n\
                   00:00:01.200 --> 00:00:01.900\nSecond\n\n";
const SRT: &str = "1\n00:00:00,200 --> 00:00:01,000\nFirst\n\n\
                   2\n00:00:01,200 --> 00:00:01,900\nSecond\n\n";

#[test]
fn serves_subtitles_from_a_file() {
    let mut server = server();
    let mut request_ = CastRequest::new(Source::File(fixture("clip.mp4")), Profile::default());
    request_.subtitles = Some(SubtitleSource::File {
        path: fixture("clip.srt"),
        stream: 0,
        encoding: None,
        class: None,
    });
    let mut cast = server.add(request_, LOCALHOST).unwrap();
    let vtt = get(&cast.webvtt_url().unwrap());
    assert_eq!(vtt.header("Content-Type"), Some("text/vtt; charset=utf-8"));
    assert_eq!(vtt.text(), VTT);
    assert_eq!(get(&cast.srt_url().unwrap()).text(), SRT);

    // Samsung TVs ask for them with the media.
    let media = request("HEAD", &cast.url(), &[("getcaptionInfo.sec", "1")]);
    assert_eq!(media.header("CaptionInfo.sec"), cast.srt_url().as_deref());

    server.set_subtitles(&mut cast, None).unwrap();
    assert_eq!(cast.webvtt_url(), None);
    assert_eq!(get(&sibling(&cast.url(), "subs.vtt")).status, 404);
}

#[test]
fn serves_the_captions_a_videos_packets_carry() {
    let mut server = server();
    let captions = SubtitleSource::Captions(0, subtitles::captions::Kind::Cea608);
    let mut request_ =
        CastRequest::new(Source::File(fixture("clip-eia608.mp4")), hls(Segments::Ts));
    request_.subtitles = Some(captions.clone());
    let cast = server.add(request_, LOCALHOST).unwrap();
    // Served as text, not drawn in.
    assert_eq!(cast.plan().subtitles, None);
    assert_eq!(cast.drawn_subtitles(Some(&captions)), None);
    assert_eq!(
        get(&cast.webvtt_url().unwrap()).text(),
        "WEBVTT\n\n00:00:00.520 --> 00:00:01.000 line:50%,center position:5% align:left\nHI\n\n\
         00:00:01.960 --> 00:00:05.960 line:50%,center position:5% align:left\nOK\n\n"
    );
    let master = get(&cast.url()).text();
    assert!(
        master.contains("#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"subs\",NAME=\"Closed captions\","),
        "{master}"
    );
    // 708's, each window where it's anchored on a 4:3 picture's grid,
    // its 32 columns as wide as the safe title area.
    let captions = SubtitleSource::Captions(0, subtitles::captions::Kind::Cea708);
    let mut request_ =
        CastRequest::new(Source::File(fixture("clip-eia608.mp4")), hls(Segments::Ts));
    request_.subtitles = Some(captions);
    let cast = server.add(request_, LOCALHOST).unwrap();
    assert_eq!(
        get(&cast.webvtt_url().unwrap()).text(),
        "WEBVTT\n\n00:00:00.520 --> 00:00:01.000 line:88.933%,end position:20%,line-left size:80% align:left\nHello\n\n\
         00:00:01.960 --> 00:00:05.960 line:88.933%,end position:20%,line-left size:80% align:left\nBye\n\n"
    );
}

#[test]
fn serves_subtitles_later_or_earlier_than_their_times() {
    let mut server = server();
    let mut delayed = |delay| {
        let mut request = CastRequest::new(Source::File(fixture("clip.mp4")), Profile::default());
        request.subtitles = Some(SubtitleSource::File {
            path: fixture("clip.srt"),
            stream: 0,
            encoding: None,
            class: None,
        });
        request.subtitle_delay = delay;
        server.add(request, LOCALHOST).unwrap()
    };
    let later = delayed(0.5);
    // The file still goes as it is.
    assert_eq!(later.plan().delivery, Delivery::File);
    assert_eq!(
        get(&later.webvtt_url().unwrap()).text(),
        "WEBVTT\n\n00:00:00.700 --> 00:00:01.500\nFirst\n\n\
         00:00:01.700 --> 00:00:02.400\nSecond\n\n"
    );
    // One past the start is cut short there.
    let earlier = delayed(-0.5);
    assert_eq!(
        get(&earlier.srt_url().unwrap()).text(),
        "1\n00:00:00,000 --> 00:00:00,500\nFirst\n\n\
         2\n00:00:00,700 --> 00:00:01,400\nSecond\n\n"
    );
    assert_eq!(
        get(&delayed(-1.5).srt_url().unwrap()).text(),
        "1\n00:00:00,000 --> 00:00:00,400\nSecond\n\n"
    );

    // At a speed, then delayed.
    let mut request = CastRequest::new(Source::File(fixture("clip.mp4")), Profile::default());
    request.subtitles = Some(SubtitleSource::File {
        path: fixture("clip.srt"),
        stream: 0,
        encoding: None,
        class: None,
    });
    request.subtitle_speed = 1.5;
    request.subtitle_delay = -0.1;
    let sped = server.add(request, LOCALHOST).unwrap();
    assert_eq!(
        get(&sped.srt_url().unwrap()).text(),
        "1\n00:00:00,200 --> 00:00:01,400\nFirst\n\n\
         2\n00:00:01,700 --> 00:00:02,750\nSecond\n\n"
    );
}

/// A cast of `name` with its sound `delay` seconds after its picture.
fn delayed(server: &mut Server, name: &str, profile: Profile, delay: f64) -> crate::Cast {
    let mut request = CastRequest::new(Source::File(fixture(name)), profile);
    request.audio_delay = delay;
    server.add(request, LOCALHOST).unwrap()
}

#[test]
fn delays_the_sound_it_repackages() {
    let mut server = server();
    // A device that would take the file gets it repackaged, for its sound
    // to be moved.
    let later = delayed(&mut server, "clip.mp4", Profile::default(), 0.5);
    assert_eq!(later.plan().delivery, Delivery::Hls(Segments::Ts));
    assert!(matches!(later.plan().audio, Some(AudioPlan::Copy { .. })));
    assert_eq!(later.plan().audio_delay, 0.5);
    let (video, audio) = fetch(&later.url(), Segments::Ts, 0);
    assert!(close(video.first(), 10.0), "{}", video.first());
    let audio = audio.unwrap();
    assert!(close(audio.first(), 10.5), "{}", audio.first());

    let earlier = delayed(&mut server, "clip.mp4", Profile::default(), -0.5);
    let (_, first) = fetch(&earlier.url(), Segments::Ts, 0);
    let (_, second) = fetch(&earlier.url(), Segments::Ts, 1);
    let (first, second) = (first.unwrap(), second.unwrap());
    // From the start, sound from half a second in.
    assert!(close(first.first(), 10.0), "{}", first.first());
    let last = second.times.iter().copied().fold(0.0, f64::max);
    assert!(last < 11.5 && last > 11.4, "{last}");

    let kind = Segments::Fmp4;
    let later = delayed(&mut server, "clip.mp4", hls(kind), 0.5);
    let (_, audio) = fetch(&later.url(), kind, 0);
    let audio = audio.unwrap();
    assert!(close(audio.first(), 10.5), "{}", audio.first());
}

#[test]
fn delays_the_sound_of_a_segment_made_from_there() {
    // Asked for first, the second segment is made by a job starting
    // there, which reads the sound from earlier on: Matroska has it beside
    // the keyframe the segment starts at, MP4 here further on.
    for name in ["clip.mp4", "clip-subs.mkv"] {
        let made = |first: bool| {
            let mut server = server();
            let cast = delayed(&mut server, name, Profile::default(), 0.5);
            let before = first.then(|| fetch(&cast.url(), Segments::Ts, 0).1.unwrap().times);
            (before, fetch(&cast.url(), Segments::Ts, 1).1.unwrap().times)
        };
        let ((before, after), (_, alone)) = (made(true), made(false));
        assert_eq!(alone, after, "{name}");
        // It carries on from the sound of the one before, a frame later.
        let end = before.unwrap().iter().copied().fold(0.0, f64::max);
        let first = alone.iter().copied().fold(f64::INFINITY, f64::min);
        assert!(
            first > end && first - end < 0.03,
            "{name}: {end} then {first}"
        );
    }
}

/// A TV that decodes the sound gets it re-encoded with the effects, from the
/// same times on, in each segment.
#[test]
fn sound_with_effects_is_in_its_segments_as_ever() {
    let mut server = server();
    let mut cast = |effects| {
        let mut request = CastRequest::new(Source::File(fixture("clip.mp4")), hls(Segments::Ts));
        request.audio_delay = 0.25;
        request.effects = effects;
        server.add(request, LOCALHOST).unwrap()
    };
    let night_mode = Effects {
        night_mode: true,
        ..Effects::default()
    };
    let (plain, with) = (cast(Effects::default()), cast(night_mode));
    assert!(matches!(plain.plan().audio, Some(AudioPlan::Copy { .. })));
    assert!(matches!(with.plan().audio, Some(AudioPlan::Encode { .. })));
    assert!(matches!(with.plan().video, Some(VideoPlan::Copy { .. })));
    // The second first, made by a job that starts there.
    for segment in [1, 0] {
        let (video, sound) = fetch(&plain.url(), Segments::Ts, segment);
        let (same_video, with) = fetch(&with.url(), Segments::Ts, segment);
        assert_eq!(same_video.times, video.times);
        let (sound, with) = (sound.unwrap(), with.unwrap());
        assert_eq!(with.codec, Id::AAC);
        // Within a frame of AAC or so.
        let off = (sound.first() - with.first()).abs();
        assert!(off < 0.05, "segment {segment} starts {off} s off");
    }
}

#[test]
fn delays_the_sound_it_re_encodes() {
    let mut server = server();
    let profile = Profile {
        audio: vec![AudioCodec::Ac3],
        ..Profile::default()
    };
    let cast = delayed(&mut server, "clip.mp4", profile, 0.5);
    assert!(matches!(cast.plan().audio, Some(AudioPlan::Encode { .. })));
    let (_, audio) = fetch(&cast.url(), Segments::Ts, 0);
    let audio = audio.unwrap();
    assert_eq!(audio.codec, Id::AC3);
    assert!(close(audio.first(), 10.5), "{}", audio.first());
}

#[test]
fn serves_subtitles_from_a_track_with_hls() {
    let mut server = server();
    let mut request_ = CastRequest::new(Source::File(fixture("clip-subs.mkv")), Profile::default());
    request_.subtitles = Some(SubtitleSource::Track(2));
    let cast = server.add(request_, LOCALHOST).unwrap();
    assert_eq!(get(&cast.webvtt_url().unwrap()).text(), VTT);
    assert_eq!(get(&cast.srt_url().unwrap()).text(), SRT);

    let master = get(&cast.url()).text();
    assert!(
        master.contains(
            "#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"subs\",NAME=\"English\",LANGUAGE=\"eng\","
        ),
        "{master}"
    );
    assert!(master.contains("SUBTITLES=\"subs\""));
    let playlist = get(&sibling(&cast.url(), "subs.m3u8")).text();
    assert_eq!(segment_names(&playlist), ["s0.vtt", "s1.vtt"]);
    let first = get(&sibling(&cast.url(), "s0.vtt")).text();
    assert!(first.starts_with("WEBVTT\nX-TIMESTAMP-MAP=MPEGTS:900000,LOCAL:00:00:00.000\n"));
    assert!(
        first.contains("First") && !first.contains("Second"),
        "{first}"
    );
    let second = get(&sibling(&cast.url(), "s1.vtt")).text();
    assert!(
        second.contains("Second") && !second.contains("First"),
        "{second}"
    );
    assert_eq!(get(&sibling(&cast.url(), "s2.vtt")).status, 404);

    // A device given them beside the media finds none in the playlist.
    let beside = Profile {
        hls_subtitles: false,
        ..Profile::default()
    };
    let mut request_ = CastRequest::new(Source::File(fixture("clip-subs.mkv")), beside);
    request_.subtitles = Some(SubtitleSource::Track(2));
    let cast = server.add(request_, LOCALHOST).unwrap();
    let master = get(&cast.url()).text();
    assert!(!master.contains("SUBTITLES"), "{master}");
    assert_eq!(get(&cast.webvtt_url().unwrap()).text(), VTT);

    // Not a subtitle track.
    let mut wrong = CastRequest::new(Source::File(fixture("clip-subs.mkv")), Profile::default());
    wrong.subtitles = Some(SubtitleSource::Track(0));
    let cast = server.add(wrong, LOCALHOST).unwrap();
    assert_eq!(get(&cast.webvtt_url().unwrap()).status, 500);
}

/// A cast of the fixture with DVD subtitles, with its subtitles or none.
pub(super) fn dvd_cast(server: &mut Server, profile: Profile, subtitles: bool) -> crate::Cast {
    let mut request = CastRequest::new(Source::File(fixture("clip-dvdsub.mkv")), profile);
    request.subtitles = subtitles.then_some(SubtitleSource::Track(2));
    server.add(request, LOCALHOST).expect("the fixture casts")
}

#[test]
fn sends_the_file_without_bitmap_subtitles_to_a_device_that_takes_only_files() {
    let mut server = server();
    let files = Profile {
        files: vec![Container::Matroska],
        hls: None,
        stream: false,
        ..Profile::default()
    };
    let cast = dvd_cast(&mut server, files, true);
    assert_eq!(cast.plan().delivery, Delivery::File);
    assert_eq!(cast.plan().subtitles, None);
    assert_eq!(cast.drawn_subtitles(Some(&SubtitleSource::Track(2))), None);
    assert_eq!(cast.plan().describe(), "as is");
}

/// The first picture of `cast`'s first segment of `kind`, decoded.
pub(super) fn first_frame(cast: &crate::Cast, kind: Segments) -> ffmpeg::frame::Video {
    let name = format!("0.{}", crate::playlist::extension(kind));
    let segment = get(&sibling(&cast.url(), &name));
    assert_eq!(segment.status, 200);
    let (mut bytes, extension) = match kind {
        Segments::Fmp4 => (get(&sibling(&cast.url(), "init.mp4")).body, "mp4"),
        Segments::Ts => (Vec::new(), "ts"),
    };
    bytes.extend(segment.body);
    let path = written(&bytes, extension);
    let mut input = ffmpeg_safe::input_file(&path).expect("the segment opens");
    let stream = input.streams().best(Type::Video).expect("video");
    let index = stream.index();
    let mut decoder = ffmpeg::codec::Context::from_parameters(stream.parameters())
        .unwrap()
        .decoder()
        .video()
        .unwrap();
    let mut frame = ffmpeg::frame::Video::empty();
    let decoded = input
        .packets()
        .filter(|(stream, _)| stream.index() == index)
        .any(|(_, packet)| {
            decoder.send_packet(&packet).unwrap();
            decoder.receive_frame(&mut frame).is_ok()
        });
    drop(input);
    let _ = fs::remove_file(&path);
    assert!(decoded, "a frame");
    frame
}
