use std::io::{Read, Write};
use std::net::Ipv4Addr;
use std::sync::mpsc;

use network::events::wait_for;

use super::*;
use crate::device::{Device, Service};
use crate::services::Offered;
use crate::testing::{Kept, started, started_at, started_by};
use crate::xml::Element;
use crate::{Described, Error, Event as Said, Media, Session, Volume};

const TRANSPORT: Offered = Offered::AvTransport;
const RENDERING: Offered = Offered::RenderingControl;
const LONG: Duration = Duration::from_secs(3600);

fn described(receiver: &Receiver<Kept>) -> Device {
    Device::describe(&receiver.serving.site.location(Ipv4Addr::LOCALHOST.into())).unwrap()
}

/// What `receiver` answers `request`, sent as it is: none if it closes
/// without one.
fn answered(receiver: &Receiver<Kept>, request: &str) -> Option<Message> {
    let mut stream = TcpStream::connect(receiver.address()).unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    stream.shutdown(std::net::Shutdown::Write).unwrap();
    Message::read(&stream, true).ok()
}

/// A request of `action`, its envelope around `body`, to `service`.
fn asking(service: Offered, action: &str, body: &str) -> String {
    let body = format!(
        "<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\">\
         <s:Body>{body}</s:Body></s:Envelope>"
    );
    format!(
        "POST /{}/control HTTP/1.1\r\nSOAPAction: \"{}#{action}\"\r\n\
         Content-Length: {}\r\n\r\n{body}",
        service.name(),
        service.kind(),
        body.len()
    )
}

/// The number of the UPnP error `message` is.
fn error_code(message: &Message) -> Option<u16> {
    assert_eq!(message.head.status(), Some(500));
    let envelope = crate::xml::Element::parse(&message.text()).unwrap();
    envelope.find("errorCode")?.text().parse().ok()
}

/// Call `action` of `service` with the instance and `args`.
fn call(service: &Service, action: &str, args: &[(&str, &str)]) -> crate::Result<soap::Answer> {
    let mut all = vec![("InstanceID", "0")];
    all.extend(args);
    soap::call(service, action, &all, LONG)
}

fn rendering(device: &Device) -> &Service {
    device.rendering_control.as_ref().unwrap()
}

fn volume_of(device: &Device) -> String {
    let answer = call(rendering(device), "GetVolume", &[("Channel", "Master")]);
    answer.unwrap().get("CurrentVolume").unwrap().to_owned()
}

fn film() -> Media {
    Media {
        url: "http://192.0.2.1:8080/film.mkv?a=1&b=2".into(),
        mime: "video/x-matroska".into(),
        features: None,
        kind: crate::Kind::Video,
        title: Some("A <Film> & more".into()),
        artist: None,
        album: None,
        album_artist: None,
        cover: None,
        duration: Some(5400.5),
        size: None,
        subtitles: None,
    }
}

/// It's described as what it is, by the name it has now.
#[test]
fn it_is_described_as_what_it_is() {
    let kept = Arc::new(Kept::default());
    let receiver = started(&kept);
    let device = described(&receiver);
    assert_eq!(device.id, receiver.udn());
    assert_eq!(device.name, "Den & <Loft>");
    assert_eq!(
        (device.manufacturer.as_str(), device.model.as_str()),
        ("Plays", "Test TV")
    );
    assert!(device.av_transport.events.is_some());
    assert!(rendering(&device).events.is_some());
    kept.core().owner.name = "Attic".into();
    assert_eq!(described(&receiver).name, "Attic");
    let get = |path: &str| {
        let message = answered(&receiver, &format!("GET {path} HTTP/1.1\r\n\r\n")).unwrap();
        (message.head.status().unwrap(), message.text())
    };
    for service in Offered::ALL {
        let (status, body) = get(&format!("/{}/scpd.xml", service.name()));
        assert_eq!((status, body), (200, service.description()));
    }
    for nothing in ["/", "/icon.png", "/AVTransport/control", "/Other/scpd.xml"] {
        assert_eq!(get(nothing).0, 404, "{nothing}");
    }
}

/// What a sender does, its owner is told, with what the metadata says;
/// and what its owner does is what it answers.
#[test]
fn its_owner_is_told_what_a_sender_does() {
    let kept = Arc::new(Kept::default());
    let receiver = started(&kept);
    let mut session = Session::connect(&described(&receiver)).unwrap();
    session.load(&film()).unwrap();
    session.play().unwrap();
    session.pause().unwrap();
    session.seek(61.9).unwrap();
    session.set_volume(0.35).unwrap();
    session.set_muted(true).unwrap();
    session.set_next(Some(&film())).unwrap();
    session.set_next(None).unwrap();
    drop(session);
    let core = kept.core();
    let notes = &core.owner;
    let Some(Told::Set { url, metadata }) = notes.told.first() else {
        panic!("{:?}", notes.told)
    };
    assert_eq!(*url, film().url);
    let read = Described::read(metadata);
    assert_eq!(read.title, film().title);
    assert_eq!(read.duration, film().duration);
    assert_eq!(read.mime.as_deref(), Some("video/x-matroska"));
    let told = [
        Told::Play,
        Told::Pause,
        Told::Seek {
            by: SeekBy::Track,
            to: 61.0,
        },
        Told::Volume(35),
        Told::Muted(true),
        Told::Next {
            url: film().url,
            metadata: film().didl(),
        },
        Told::Next {
            url: String::new(),
            metadata: String::new(),
        },
    ];
    for told in told {
        assert!(notes.told.contains(&told), "{told:?} of {:?}", notes.told);
    }
    let gone: Vec<bool> = (notes.heard.iter())
        .filter_map(|heard| match heard {
            Heard::Gone { unsubscribed, .. } => Some(*unsubscribed),
            _ => None,
        })
        .collect();
    assert_eq!(gone, [true, true], "both unsubscribed as it went");
}

/// What it answers a sender that asks is what its owner does.
#[test]
fn it_answers_with_what_its_owner_does() {
    let kept = Arc::new(Kept::default());
    let receiver = started(&kept);
    let device = described(&receiver);
    let asked = |action: &str| call(&device.av_transport, action, &[]).unwrap();
    let nothing = asked("GetTransportInfo");
    assert_eq!(
        nothing.get("CurrentTransportState"),
        Some("NO_MEDIA_PRESENT")
    );
    assert_eq!(asked("GetMediaInfo").get("NrTracks"), Some("0"));
    {
        let playback = &mut kept.core().owner.playback;
        playback.url = film().url;
        playback.metadata = film().didl();
        playback.state = TransportState::Stopped;
        playback.failed = true;
        playback.position = 61.25;
        playback.duration = 5400.5;
        playback.volume = 7;
        playback.muted = true;
        playback.next_url = "http://192.0.2.1:8080/next.mkv?a=1&b=2".into();
        playback.next_metadata = "<DIDL-Lite/>".into();
    }
    let position = asked("GetPositionInfo");
    let of = |name: &str| position.get(name).map(str::to_owned);
    assert_eq!(of("TrackURI"), Some(film().url));
    assert_eq!(of("TrackMetaData"), Some(film().didl()));
    assert_eq!(of("RelTime").as_deref(), Some("0:01:01.250"));
    assert_eq!(of("TrackDuration").as_deref(), Some("1:30:00.500"));
    let transport = asked("GetTransportInfo");
    assert_eq!(transport.get("CurrentTransportState"), Some("STOPPED"));
    assert_eq!(
        transport.get("CurrentTransportStatus"),
        Some("ERROR_OCCURRED")
    );
    let media = asked("GetMediaInfo");
    assert_eq!(media.get("NrTracks"), Some("1"));
    assert_eq!(media.get("CurrentURI"), Some(film().url.as_str()));
    assert_eq!(
        media.get("NextURI"),
        Some("http://192.0.2.1:8080/next.mkv?a=1&b=2")
    );
    assert_eq!(media.get("NextURIMetaData"), Some("<DIDL-Lite/>"));
    assert_eq!(volume_of(&device), "7");
    let mute = call(rendering(&device), "GetMute", &[("Channel", "Master")]);
    assert_eq!(mute.unwrap().get("CurrentMute"), Some("1"));
    kept.core().owner.playback.track = Some("http://192.0.2.1/other".into());
    let track = asked("GetPositionInfo");
    assert_eq!(track.get("TrackURI"), Some("http://192.0.2.1/other"));
    let plays: Vec<Option<String>> = (device.capabilities().unwrap())
        .into_iter()
        .map(|it| it.profile)
        .collect();
    assert_eq!(plays, [Some("AVC_MP4_HP_HD_AAC,X".into()), None]);
    assert!(kept.core().owner.told.is_empty(), "only asked");
}

/// A malformed action is refused with a UPnP error, and what isn't a
/// request at all is let go of; and it keeps serving.
#[test]
fn what_is_malformed_is_refused_and_it_keeps_serving() {
    let kept = Arc::new(Kept::default());
    let receiver = started(&kept);
    let device = described(&receiver);
    let play = format!("<u:Play xmlns:u=\"{}\">", TRANSPORT.kind());
    let instance = "<InstanceID>0</InstanceID>";
    let speed = "<Speed>1</Speed>";
    let volume = |volume: &str| {
        let body = format!(
            "<u:SetVolume xmlns:u=\"x\">{instance}<Channel>Master</Channel>\
             <DesiredVolume>{volume}</DesiredVolume></u:SetVolume>"
        );
        asking(RENDERING, "SetVolume", &body)
    };
    let refused = [
        (asking(TRANSPORT, "Play", ""), 401),
        (asking(TRANSPORT, "Play", &play), 401),
        (asking(TRANSPORT, "Play", "<u:Stop xmlns:u=\"x\"/>"), 401),
        (asking(TRANSPORT, "Fly", "<u:Fly xmlns:u=\"x\"/>"), 401),
        (
            asking(TRANSPORT, "GetVolume", "<u:GetVolume xmlns:u=\"x\"/>"),
            401,
        ),
        // Another service's, asked of this one.
        (
            asking(RENDERING, "Stop", "<u:Stop xmlns:u=\"x\"/>")
                .replace("/RenderingControl/control", "/AVTransport/control"),
            401,
        ),
        ("POST /AVTransport/control HTTP/1.1\r\n\r\n".to_owned(), 401),
        (asking(TRANSPORT, "Play", &format!("{play}</u:Play>")), 402),
        (
            asking(TRANSPORT, "Play", &format!("{play}{instance}</u:Play>")),
            402,
        ),
        (
            asking(
                TRANSPORT,
                "Play",
                &format!("{play}<InstanceID>1</InstanceID>{speed}</u:Play>"),
            ),
            718,
        ),
        (
            asking(
                TRANSPORT,
                "Play",
                &format!("{play}{instance}<Speed>2</Speed></u:Play>"),
            ),
            717,
        ),
        (volume("101"), 601),
        (volume("loud"), 402),
        (volume("-1"), 402),
    ];
    for (request, code) in refused {
        let answer = answered(&receiver, &request).expect("an answer");
        assert_eq!(error_code(&answer), Some(code), "{request}");
        assert_eq!(volume_of(&device), "40", "it still serves");
    }
    for nonsense in [
        "",
        "\r\n\r\n",
        "POST /AVTransport/control HTTP/1.1\r\nContent-Length: x\r\n\r\n",
    ] {
        assert_eq!(answered(&receiver, nonsense), None, "{nonsense:?}");
    }
    let no_request = answered(&receiver, "what is this\r\n\r\n").unwrap();
    assert_eq!(no_request.head.status(), Some(400));
    assert_eq!(volume_of(&device), "40", "it still serves");
    let core = kept.core();
    assert!(core.owner.told.is_empty(), "{:?}", core.owner.told);
}

/// A seek by what it doesn't take, or to no time, is refused as renderers
/// refuse it, and its owner isn't told.
#[test]
fn a_seek_it_does_not_take_is_refused() {
    let kept = Arc::new(Kept::default());
    let receiver = started(&kept);
    let device = described(&receiver);
    let seek = |unit: &str, target: &str| {
        let args = [("Unit", unit), ("Target", target)];
        call(&device.av_transport, "Seek", &args).map(drop)
    };
    for unit in ["TRACK_NR", "X_DLNA_REL_BYTE", "rel_time", ""] {
        let refused = seek(unit, "0:00:10");
        assert!(
            matches!(refused, Err(Error::Upnp { code: 710, .. })),
            "{unit}: {refused:?}"
        );
    }
    for target in ["", "10", "-0:00:10", "0:-1:00", "a:b:c", "NOT_IMPLEMENTED"] {
        let refused = seek("REL_TIME", target);
        assert!(
            matches!(refused, Err(Error::Upnp { code: 711, .. })),
            "{target}: {refused:?}"
        );
    }
    assert!(kept.core().owner.told.is_empty());
    seek("ABS_TIME", "1:00:10.5").unwrap();
    let told = Told::Seek {
        by: SeekBy::Media,
        to: 3610.5,
    };
    assert_eq!(kept.core().owner.told, [told]);
    // What its owner can't do is refused as it says.
    kept.core().owner.refuses = Some(Fault::TransitionNotAvailable);
    let refused = seek("REL_TIME", "0:00:10");
    assert!(
        matches!(refused, Err(Error::Upnp { code: 701, .. })),
        "{refused:?}"
    );
}

/// Subscribed senders are told what its owner does as that changes, in
/// order, and nothing that hasn't changed, nor as one only asks or is
/// refused.
#[test]
fn who_subscribed_is_told_what_changes() {
    let kept = Arc::new(Kept::default());
    let receiver = started(&kept);
    let device = described(&receiver);
    let mut session = Session::connect(&device).unwrap();
    let heard = |session: &mut Session, level: f32| {
        let wanted = Said::Volume(Volume {
            level,
            muted: false,
        });
        wait_for(session, |event| *event == wanted).is_some()
    };
    assert!(heard(&mut session, 0.4), "what it is, as it subscribes");
    kept.core().changed();
    kept.core().owner.playback.volume = 50;
    kept.core().changed();
    kept.core().changed();
    assert!(heard(&mut session, 0.5));
    kept.core().owner.playback.state = TransportState::Playing;
    kept.core().changed();
    let playing = wait_for(
        &mut session,
        |event| matches!(event, Said::Status(status) if status.state == TransportState::Playing),
    );
    assert!(playing.is_some());
    // Of what was sent: each service's first, and the one that changed.
    let sent = || -> Vec<u32> {
        let core = kept.core();
        core.subscriptions.iter().map(|it| it.seq).collect()
    };
    assert_eq!(sent(), [2, 2]);
    kept.core().owner.playback.volume = 60;
    // Each is answered once all that the one before does is done.
    let loud = [("Channel", "Master"), ("DesiredVolume", "loud")];
    assert!(call(rendering(&device), "SetVolume", &loud).is_err());
    for _ in 0..2 {
        assert_eq!(volume_of(&device), "60");
    }
    assert_eq!(sent(), [2, 2]);
}

/// An event says what it plays, and what it's to play next.
#[test]
fn an_event_says_what_is_next() {
    let mut playback = Kept::default().core().owner.playback.clone();
    playback.url = "http://192.0.2.1:8080/film.mkv?a=1&b=2".into();
    playback.next_url = "http://192.0.2.1:8080/next.mkv?a=1&b=2".into();
    let event = Element::parse(&last_change(Offered::AvTransport, &playback)).unwrap();
    let change = event
        .child("property")
        .and_then(|property| property.child("LastChange"))
        .expect("a LastChange");
    let change = Element::parse(change.text().trim()).unwrap();
    let instance = change.child("InstanceID").unwrap();
    let said = |name: &str| instance.child(name).and_then(|it| it.attribute("val"));
    assert_eq!(said("AVTransportURI"), Some(playback.url.as_str()));
    assert_eq!(said("NextAVTransportURI"), Some(playback.next_url.as_str()));
}

/// A subscription's events go to the sender that subscribed alone, and
/// only to a sender that says where: it could have them sent to anyone.
#[test]
fn events_go_only_to_the_sender_that_subscribed() {
    let kept = Arc::new(Kept::default());
    let receiver = started(&kept);
    let subscribe = |service: &str, headers: &str| {
        let request = format!("SUBSCRIBE /{service}/event HTTP/1.1\r\n{headers}\r\n");
        answered(&receiver, &request).unwrap().head.status()
    };
    let refused = [
        "NT: upnp:event\r\n",
        "CALLBACK: <http://127.0.0.1:1/e>\r\n",
        "CALLBACK: <http://192.0.2.1:1/e>\r\nNT: upnp:event\r\n",
        "CALLBACK: <http://localhost.example:1/e>\r\nNT: upnp:event\r\n",
        "CALLBACK: nowhere\r\nNT: upnp:event\r\n",
        "SID: uuid:never\r\n",
    ];
    for headers in refused {
        assert_eq!(subscribe("AVTransport", headers), Some(412), "{headers}");
    }
    let own = "CALLBACK: <http://127.0.0.1:1/e>\r\nNT: upnp:event\r\n";
    assert_eq!(subscribe("ConnectionManager", own), Some(404));
    let unsubscribe = "UNSUBSCRIBE /AVTransport/event HTTP/1.1\r\nSID: uuid:never\r\n\r\n";
    let unknown = answered(&receiver, unsubscribe).unwrap();
    assert_eq!(unknown.head.status(), Some(412));
    assert!(kept.core().owner.heard.is_empty());
    assert_eq!(subscribe("AVTransport", own), Some(200));
    let core = kept.core();
    let [Heard::Subscribed { callback, at, .. }] = core.owner.heard.as_slice() else {
        panic!("{:?}", core.owner.heard)
    };
    assert_eq!(callback, "http://127.0.0.1:1/e");
    assert_eq!(*at, IpAddr::from(Ipv4Addr::LOCALHOST));
}

/// A subscription lasts as long as it's told it does from when it was
/// made or renewed; then it's over, as when its sender is gone.
#[test]
fn a_subscription_that_is_not_renewed_ends() {
    let clock = Clock::stepped(Instant::now());
    let kept = Arc::new(Kept::default());
    let receiver = started_by(&kept, clock.clone());
    let subscribe = |headers: &str| {
        let request = format!("SUBSCRIBE /AVTransport/event HTTP/1.1\r\n{headers}\r\n");
        let answer = answered(&receiver, &request).unwrap();
        assert_eq!(answer.head.status(), Some(200));
        assert_eq!(answer.header("TIMEOUT"), Some("Second-300"));
        answer.header("SID").unwrap().to_owned()
    };
    // Its events go nowhere: nothing listens there.
    let own = "CALLBACK: <http://127.0.0.1:1/e>\r\nNT: upnp:event\r\n";
    let renewed = subscribe(own);
    let first = subscribe(own);
    clock.until_waiting(1);
    clock.step(SUBSCRIPTION / 2);
    assert_ne!(first, renewed);
    assert_eq!(subscribe(&format!("SID: {renewed}\r\n")), renewed);
    clock.until_waiting(1);
    clock.step(SUBSCRIPTION / 2);
    let gone = |sid: &str| {
        let gone = Heard::Gone {
            sid: sid.to_owned(),
            unsubscribed: false,
        };
        let core = kept.0.wait_until(|core| core.owner.heard.contains(&gone));
        core.subscriptions.len()
    };
    assert_eq!(gone(&first), 1, "the other lasts");
    clock.until_waiting(1);
    clock.step(SUBSCRIPTION / 2);
    assert_eq!(gone(&renewed), 0);
}

/// The state of a receiver, with what goes with the last of the threads that
/// reach it.
struct Reached {
    kept: Kept,
    _reached: mpsc::Sender<()>,
}

impl Keeper for Reached {
    type Owner = <Kept as Keeper>::Owner;

    fn with<T>(&self, act: impl FnOnce(&mut Core<Self::Owner>) -> T) -> T {
        self.kept.with(act)
    }
}

/// Let go of, none of its threads is left, though its state still is.
#[test]
fn stopped_it_ends_every_thread() {
    let (reached, gone) = mpsc::channel();
    let kept = Arc::new(Reached {
        kept: Kept::default(),
        _reached: reached,
    });
    let receiver = started_at(&kept, Ipv4Addr::LOCALHOST.into(), Clock::system());
    // As the state is, wherever it's kept.
    let events = kept.with(|core| core.events.clone());
    assert!(events.is_some());
    drop((receiver, kept));
    assert!(gone.recv().is_err(), "no thread reaches its state");
}

/// Stopped, it sends no one what's still queued for them.
#[test]
fn stopped_it_sends_nothing_that_is_queued() {
    let sender = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    sender.set_nonblocking(true).unwrap();
    let callback = format!("http://{}/e", sender.local_addr().unwrap());
    let clock = Clock::stepped(Instant::now());
    let (events, sent) = clock::channel(&clock);
    let queued = events.send(Sending::Event(Event {
        sid: "uuid:1".into(),
        callback: Url::parse(&callback).unwrap(),
        seq: 0,
        body: String::new(),
    }));
    assert!(queued.is_ok());
    let stop = Stop::default();
    stop.stop();
    send_events(&Kept::default(), &clock, &sent, &stop);
    let came = sender.accept().map(|_| ()).map_err(|err| err.kind());
    assert_eq!(came, Err(io::ErrorKind::WouldBlock));
}

/// Let go of, it takes no more senders; one that came and says nothing
/// doesn't keep it.
#[test]
fn stopped_it_takes_no_more_senders() {
    let kept = Arc::new(Kept::default());
    let receiver = started(&kept);
    let mut silent = TcpStream::connect(receiver.address()).unwrap();
    assert_eq!(volume_of(&described(&receiver)), "40");
    let address = receiver.address();
    drop(receiver);
    assert!(TcpStream::connect(address).is_err());
    // What it does by itself after that is told to no one.
    kept.core().owner.playback.volume = 50;
    kept.core().changed();
    // Let go of once it's given up, or says something it can't read.
    silent.shutdown(std::net::Shutdown::Write).unwrap();
    assert_eq!(silent.read(&mut [0; 8]).unwrap_or(0), 0);
}
