use std::io::Write as _;
use std::net::TcpStream;
use std::sync::mpsc;

use airplay::Features;
use airplay::fake::{FakeReceiver, Kind};

use super::*;
use crate::audio::speaker_formats::SpeakerFormats;
use crate::cast::pairings::Said;
use crate::files::Folder;
use airplay::{Format, Sound};
use media::Mixer;
use media::output::DeviceEvent;
use network::http::Message;

fn speakers(fakes: &[&FakeReceiver]) -> Speakers {
    found(fakes.iter().map(|fake| fake.device()).collect())
}

/// Speakers that have found `receivers`.
fn found(receivers: Vec<airplay::Device>) -> Speakers {
    Speakers::with(receivers, Arc::new(Pairings::load(&Folder::app(), None)))
}

fn output() -> AudioOutput {
    AudioOutput::with_mixer(Mixer::new(48_000))
}

#[test]
fn receivers_that_play_sound_are_outputs_by_an_id_of_their_own() {
    let speaker = FakeReceiver::start(Kind::Speaker);
    let tv = FakeReceiver::start(Kind::Tv { pin: "1234" });
    let mut listed = speakers(&[&speaker, &tv]).list();
    listed.sort_by(|a, b| a.name.cmp(&b.name));
    let names: Vec<&str> = listed.iter().map(|output| output.name.as_str()).collect();
    assert_eq!(names, ["Fake Speaker", "Fake TV"], "a TV for its sound too");
    assert!(listed.iter().all(|output| Speakers::owns(&output.id)));
    assert_eq!(listed[0].id, format!("airplay:{}", speaker.device().id));
    assert!(!Speakers::owns("coreaudio:BuiltInSpeakerDevice"));
}

#[test]
fn a_receiver_that_only_shows_video_is_no_output() {
    let tv = FakeReceiver::start(Kind::Tv { pin: "1234" });
    let mut screen = tv.device();
    screen.features = Features(screen.features.0 & !(1 << Features::AUDIO));
    let speakers = found(vec![screen]);
    assert!(speakers.list().is_empty());
    let id = format!("airplay:{}", tv.device().id);
    let opened = speakers.open(&mut output(), &id, |_| {});
    assert!(matches!(opened, Err(OpenError::Missing)), "{opened:?}");
}

#[test]
fn a_speaker_is_told_its_own_volume_once_as_it_starts() {
    let speaker = FakeReceiver::start(Kind::Speaker);
    speaker.state().volume_db = -12.0;
    let speakers = speakers(&[&speaker]);
    let id = &speakers.list()[0].id;
    let mixer = Mixer::new(48_000);
    let mut output = AudioOutput::with_mixer(Arc::clone(&mixer));
    let playing = speakers.open(&mut output, id, |_| {}).expect("playing");
    assert_eq!(playing.name, "Fake Speaker");
    assert_eq!(playing.id.as_deref(), Some(id.as_str()));
    assert_eq!(playing.rate, 44_100);
    assert_eq!(mixer.sample_rate(), 44_100, "the mixer mixes at its rate");
    let state = speaker.state();
    let set: Vec<String> = state
        .requests
        .iter()
        .filter(|request| request.method == "SET_PARAMETER")
        .map(|request| String::from_utf8_lossy(&request.body).trim().to_owned())
        .collect();
    assert_eq!(set, ["volume: -12.000000"], "where it was, once");
}

/// Nothing else on the network is let ask till a speaker is there to.
#[test]
fn what_speakers_ask_is_taken_from_the_first_played_through() {
    let speaker = FakeReceiver::start(Kind::Speaker);
    let speakers = speakers(&[&speaker]);
    let id = &speakers.list()[0].id;
    assert_eq!(speakers.remote_port(), 0, "no port open");
    let mut first = output();
    speakers.open(&mut first, id, |_| {}).expect("playing");
    let port = speakers.remote_port();
    assert_ne!(port, 0);
    let mut second = output();
    speakers.open(&mut second, id, |_| {}).expect("playing");
    assert_eq!(speakers.remote_port(), port, "the same for the next");
}

/// A speaker asks by the token of its stream, which each request it got
/// names, and by no other. Its stream closed, it's turned away.
#[test]
fn a_speaker_asks_by_its_streams_token_till_the_stream_is_closed() {
    let speaker = FakeReceiver::start(Kind::Speaker);
    let speakers = speakers(&[&speaker]);
    let id = &speakers.list()[0].id;
    assert!(speakers.tokens().is_empty());
    let mut output = output();
    let (events, heard) = mpsc::channel();
    let tell = move |event| events.send(event).unwrap_or_default();
    speakers.open(&mut output, id, tell).expect("playing");
    let [token] = speakers.tokens()[..] else {
        panic!("{:?}", speakers.tokens());
    };
    let named = token.to_string();
    let told = (speaker.state().requests.iter())
        .any(|request| request.header("Active-Remote") == Some(named.as_str()));
    assert!(told, "the speaker doesn't know it");

    let port = speakers.remote_port();
    assert_eq!(ask(port, token.wrapping_add(1)), 403);
    assert_eq!(ask(port, token), 204);
    let event = heard.recv().unwrap();
    assert!(
        matches!(event, DeviceEvent::Asked(airplay::Command::Pause)),
        "{event:?}"
    );
    drop(output);
    assert!(speakers.tokens().is_empty(), "kept");
    assert_eq!(ask(port, token), 403);
}

/// The status a speaker is answered as it asks at `port` to pause, by
/// `token`.
fn ask(port: u16, token: u32) -> u16 {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    let request = format!("GET /ctrl-int/1/pause HTTP/1.1\r\nActive-Remote: {token}\r\n\r\n");
    stream.write_all(request.as_bytes()).unwrap();
    let answer = Message::read(&mut stream, false).unwrap();
    answer.head.status().unwrap()
}

/// A speaker that lists every format gets the best, the mixer at its rate;
/// one that played in a format before starts there instead; and one lost
/// before it settled starts a format down the next time.
#[test]
fn a_speaker_gets_its_best_format_or_starts_where_it_played_before() {
    let speaker = FakeReceiver::start(Kind::Speaker);
    speaker.state().list_formats(0x3ff_fffc);
    let formats = Arc::new(SpeakerFormats::load(&Folder::default()));
    let speakers = speakers(&[&speaker]).keeping(formats.clone());
    let receiver = speaker.device().id;
    let id = &speakers.list()[0].id;
    let mut output = output();
    let (told, heard) = std::sync::mpsc::channel();
    let playing = speakers
        .open(&mut output, id, move |event| {
            let _ = told.send(event);
        })
        .expect("playing");
    assert_eq!(playing.rate, 48_000, "PCM, 24-bit stereo at 48 kHz");
    assert!(speaker.wait_for(|state| !state.packets.is_empty()));
    speaker.end_session();
    assert_eq!(heard.recv(), Ok(DeviceEvent::Lost));
    assert_eq!(
        formats.start_for(&receiver),
        Some(Sound::buffered(Format::ALL[1])),
        "a format down, which it takes in realtime"
    );

    formats.record_success(&receiver, Sound::realtime(Format::ALAC));
    let playing = speakers.open(&mut output, id, |_| {}).expect("playing");
    assert_eq!(playing.rate, 44_100, "where it played before");
    assert!(speaker.wait_for(|state| {
        state
            .packets
            .values()
            .any(|packet| packet.format == Format::ALAC)
    }));
}

#[test]
fn one_not_found_is_missing_and_a_tv_wants_its_pin_until_paired() {
    let tv = FakeReceiver::start(Kind::Tv { pin: "1234" });
    let speakers = speakers(&[&tv]);
    let id = speakers.list()[0].id.clone();
    let mut output = output();
    let gone = speakers.open(&mut output, "airplay:00:00:00:00:00:00", |_| {});
    assert!(matches!(gone, Err(OpenError::Missing)), "{gone:?}");
    let unpaired = speakers.open(&mut output, &id, |_| {});
    assert!(matches!(unpaired, Err(OpenError::NeedsPin)), "{unpaired:?}");

    speakers
        .pair(&id)
        .and_then(|pairing| pairing.finish("1234"))
        .expect("paired");
    let playing = speakers.open(&mut output, &id, |_| {}).expect("playing");
    assert_eq!(playing.name, "Fake TV");
    assert!(tv.wait_for(|state| !state.packets.is_empty()));
}

/// A TV with a password plays the sound once given it, and a wrong one
/// isn't taken.
#[test]
fn a_tv_with_a_password_wants_it_until_given_it() {
    let tv = FakeReceiver::start(Kind::PasswordTv { password: "aaa" });
    let speakers = speakers(&[&tv]);
    let id = speakers.list()[0].id.clone();
    let mut output = output();
    let asked = speakers.open(&mut output, &id, |_| {});
    assert!(matches!(asked, Err(OpenError::NeedsPassword)), "{asked:?}");
    assert!(
        speakers
            .pair(&id)
            .and_then(|pairing| pairing.finish("aab"))
            .is_err()
    );
    let asked = speakers.open(&mut output, &id, |_| {});
    assert!(matches!(asked, Err(OpenError::NeedsPassword)), "{asked:?}");

    speakers
        .pair(&id)
        .and_then(|pairing| pairing.finish("aaa"))
        .expect("given it");
    let playing = speakers.open(&mut output, &id, |_| {}).expect("playing");
    assert_eq!(playing.name, "Fake Password TV");
    assert!(tv.wait_for(|state| !state.packets.is_empty()));
}

/// A password kept goes only to a receiver that says of itself what it
/// said as it was kept: one with its id that says another key, or AirPlay
/// 1 where it spoke AirPlay 2, isn't given it, and it's asked for again.
#[test]
fn a_password_kept_goes_only_to_the_receiver_as_it_was_kept() {
    let tv = FakeReceiver::start(Kind::PasswordTv { password: "aaa" });
    let real = tv.device();
    // The password kept as `kept_as` said, `found` found: whether it's
    // given, and what it opens.
    let open = |kept_as: &airplay::Device, found: airplay::Device| {
        tv.state().requests.clear();
        let speakers = self::found(vec![found]);
        let password = airplay::Credentials::password("aaa");
        (speakers.pairings).keep(&real.id, &real.name, Said::of(kept_as), &password);
        let id = speakers.list()[0].id.clone();
        let opened = speakers.open(&mut output(), &id, |_| {});
        let given = (tv.state().requests.iter()).any(|r| r.header("Authorization").is_some());
        (opened, given)
    };
    let (opened, given) = open(&real, real.clone());
    assert!(given && opened.is_ok(), "as it was: {opened:?}");

    let mut other_key = real.clone();
    other_key.public_key = Some([7; 32]);
    let (opened, given) = open(&real, other_key);
    assert!(
        matches!(opened, Err(OpenError::NeedsPassword)),
        "{opened:?}"
    );
    assert!(!given, "another key");

    let mut airplay2 = real.clone();
    airplay2.features = Features(real.features.0 | 1 << Features::UNIFIED_MEDIA_CONTROL);
    let (opened, given) = open(&airplay2, real.clone());
    assert!(
        matches!(opened, Err(OpenError::NeedsPassword)),
        "{opened:?}"
    );
    assert!(!given, "AirPlay 1 where it spoke AirPlay 2");
}

#[test]
fn one_that_turns_this_computer_away_says_what_lets_it_in() {
    let speaker = FakeReceiver::start(Kind::Speaker);
    speaker.state().refuse_pairing = true;
    let speakers = speakers(&[&speaker]);
    let id = speakers.list()[0].id.clone();
    let Err(OpenError::Failed(why)) = speakers.open(&mut output(), &id, |_| {}) else {
        panic!("it doesn't play")
    };
    assert!(
        why.to_string()
            .starts_with("it lets only some devices play to it"),
        "{why}"
    );
}

#[test]
fn credentials_it_turns_down_ask_for_its_pin_again_and_are_kept_till_then() {
    let tv = FakeReceiver::start(Kind::Tv { pin: "1234" });
    let other = FakeReceiver::start(Kind::Tv { pin: "1234" });
    let speakers = speakers(&[&tv]);
    // Paired with another, as one reset since.
    let credentials = airplay::PinPairing::start(&other.device())
        .and_then(|pairing| pairing.finish("1234"))
        .expect("paired with the other");
    let device = tv.device();
    speakers
        .pairings
        .keep(&device.id, &device.name, Said::of(&device), &credentials);
    let id = speakers.list()[0].id.clone();
    let opened = speakers.open(&mut output(), &id, |_| {});
    assert!(matches!(opened, Err(OpenError::NeedsPin)), "{opened:?}");
    assert_eq!(
        speakers.pairings.credentials(&device.id),
        Some(credentials),
        "kept till it's paired again"
    );
}

/// A test's speakers find its fakes, and those it sets instead later.
#[test]
fn a_tests_speakers_find_its_fakes_as_it_sets_them() {
    let first = FakeReceiver::start(Kind::Speaker);
    let then = FakeReceiver::start(Kind::Speaker);
    let speakers = speakers(&[&first]);
    let ids = |speakers: &Speakers| -> Vec<String> {
        (speakers.found.all().into_iter().map(|found| found.id)).collect()
    };
    assert_eq!(ids(&speakers), [first.device().id]);
    speakers.set_fakes(vec![then.device()]);
    assert_eq!(ids(&speakers), [then.device().id]);
}

/// Listening on this computer's loopback alone, on any free ports.
fn listening() -> airplay::Result<Ptp> {
    let here = Ipv4Addr::LOCALHOST.into();
    Ok(Ptp::listen(airplay::Clock::system(), 1, here, (0, 0), 320)?)
}

#[test]
fn streams_share_a_follower_till_the_last_lets_go_of_it() {
    let follower = Follower::default();
    let first = follower.get(listening).expect("a follower");
    let again = || panic!("one is there");
    let second = follower.get(again).expect("the same");
    assert!(Arc::ptr_eq(&first, &second));
    let ended = Arc::downgrade(&first);
    drop((first, second));
    assert!(ended.upgrade().is_none(), "its ports are free again");
    let mut started = false;
    let next = follower.get(|| {
        started = true;
        listening()
    });
    assert!(next.is_some() && started, "a new one");
}

/// Two sets of speakers each have a follower of their own.
#[test]
fn followers_of_two_sets_are_two() {
    let sets = [Follower::default(), Follower::default()];
    let [one, other] = sets.each_ref().map(|set| set.get(listening).unwrap());
    assert!(!Arc::ptr_eq(&one, &other));
    assert_ne!(one.addresses(), other.addresses());
}

#[test]
fn a_follower_that_doesnt_start_is_tried_again_for_the_next_stream() {
    let follower = Follower::default();
    let taken = || Err(airplay::Error::Io(std::io::ErrorKind::AddrInUse.into()));
    assert!(follower.get(taken).is_none(), "no buffered sound");
    assert!(follower.get(listening).is_some());
}
