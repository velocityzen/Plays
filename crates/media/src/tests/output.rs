use std::cell::RefCell;
use std::net::Ipv4Addr;
use std::sync::OnceLock;
use std::sync::atomic::AtomicU64;
use std::sync::mpsc;

use airplay::fake::{FakeReceiver, Kind};
use airplay::{Remote, Sender, Streams, StreamsKeeper};
use futures::StreamExt as _;

use super::*;
use crate::audio::{AudioChunk, AudioSource};
use crate::clock::{Clock, Time};
use crate::testing::until;

#[cfg(target_os = "macos")]
#[path = "output+macos.rs"]
mod macos;

#[cfg(target_os = "linux")]
#[path = "output+linux.rs"]
mod linux;

/// A player in `mixer` playing two seconds of `level` from `pts`, at
/// 48 kHz.
fn playing_in(mixer: &Mixer, level: f32, pts: f64) -> Arc<AudioSource> {
    playing(mixer, vec![level; 96_000 * SOURCE_CHANNELS], pts)
}

/// A player in `mixer` playing interleaved stereo `samples` from `pts`,
/// at 48 kHz.
fn playing(mixer: &Mixer, samples: Vec<f32>, pts: f64) -> Arc<AudioSource> {
    let clock = Arc::new(Clock::new());
    clock.set(pts);
    clock.start();
    let source = Arc::new(AudioSource::new(
        clock,
        Arc::new(AtomicU64::new(0)),
        48_000,
        1.0,
    ));
    source.push(AudioChunk {
        pts,
        samples,
        pos: 0,
        rate: 48_000,
        boosted: false,
        pauses: Vec::new(),
    });
    source.set_playing(true);
    mixer.add_source(source.clone());
    source
}

/// A player in `mixer` playing two seconds of a tone from `pts`, at
/// 48 kHz: a fifth apart in the two channels, rising from silence.
fn tone_in(mixer: &Mixer, pts: f64) -> Arc<AudioSource> {
    let samples = (0..96_000)
        .flat_map(|i| {
            let t = f64::from(i) / 48_000.0;
            let level = (t * 4.0).min(0.5);
            let left = (t * 440.0 * std::f64::consts::TAU).sin() * level;
            let right = (t * 660.0 * std::f64::consts::TAU).sin() * level * 0.7;
            [left as f32, right as f32]
        })
        .collect();
    playing(mixer, samples, pts)
}

/// ALAC frames as FFmpeg's own decoder takes them back, as a receiver
/// that isn't the fake's does: AirPlay's parameters in the cookie it's
/// given, as Shairport Sync gives them. From -1 to 1.
fn decoded_by_ffmpeg(frames: &[Vec<u8>]) -> Vec<f32> {
    use ffmpeg_next::format::{Sample, sample};
    use ffmpeg_next::{Packet, codec, decoder, frame};
    ffmpeg_next::init().unwrap();
    let alac = decoder::find(codec::Id::ALAC).expect("FFmpeg's ALAC decoder");
    let parameters = codec::Parameters::from(codec::Context::new_with_codec(alac).decoder());
    // Its size, its kind and version, then the `fmtp`'s: frames, version,
    // bits, the history's multiplier, start and limit, channels, the
    // longest run, the most bytes and the bit rate unsaid, and the rate.
    let mut cookie = vec![0, 0, 0, 36];
    cookie.extend(b"alac");
    cookie.extend([0; 4]);
    cookie.extend(352u32.to_be_bytes());
    cookie.extend([0, 16, 40, 10, 14, 2]);
    cookie.extend(255u16.to_be_bytes());
    cookie.extend([0; 8]);
    cookie.extend(44_100u32.to_be_bytes());
    let parameters = ffmpeg_safe::with_extradata(&parameters, &cookie).unwrap();
    let mut decoder = codec::Context::from_parameters(parameters)
        .unwrap()
        .decoder()
        .audio()
        .unwrap();
    let mut samples = Vec::new();
    let mut decoded = frame::Audio::empty();
    for bytes in frames {
        decoder.send_packet(&Packet::copy(bytes)).unwrap();
        while decoder.receive_frame(&mut decoded).is_ok() {
            assert_eq!(decoded.format(), Sample::I16(sample::Type::Planar));
            let length = decoded.samples() * 2;
            let channel = |index: usize| -> Vec<i16> {
                decoded.data(index)[..length]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|bytes| i16::from_ne_bytes(*bytes))
                    .collect()
            };
            let (left, right) = (channel(0), channel(1));
            samples.extend(left.into_iter().zip(right).flat_map(|(l, r)| [l, r]));
        }
    }
    samples
        .into_iter()
        .map(|sample| f32::from(sample) / 32_768.0)
        .collect()
}

/// `speaker`, connected to for sound.
fn connect(speaker: &FakeReceiver) -> (AudioStream, Receiver<ReceiverEvent>) {
    AudioStream::connect(&speaker.device(), None, &Sender::new("Plays"))
        .expect("connected to the fake")
}

/// Play through `speaker`, connected on `clock`, telling `told` what
/// happens to it.
fn speaking_by(
    speaker: &FakeReceiver,
    clock: &network::clock::Clock,
    told: mpsc::Sender<DeviceEvent>,
) -> AudioOutput {
    let (stream, events) = connect_by(speaker, clock);
    play_by(speaker, stream, events, told)
}

/// `speaker`, connected to for sound on `clock`.
fn connect_by(
    speaker: &FakeReceiver,
    clock: &network::clock::Clock,
) -> (AudioStream, Receiver<ReceiverEvent>) {
    AudioStream::connect_with_clock(
        &speaker.device(),
        None,
        &Sender::new("Plays"),
        None,
        &|_| None,
        clock.clone(),
    )
    .expect("connected to the fake")
}

/// A stream to `speaker`, which takes ALAC buffered, following its PTP
/// clock from here, on `clock`.
fn connect_buffered(
    speaker: &FakeReceiver,
    clock: &network::clock::Clock,
) -> (AudioStream, Receiver<ReceiverEvent>, Arc<airplay::Ptp>) {
    let here = std::net::Ipv4Addr::LOCALHOST.into();
    let me = 0x0200_00FF_FE00_0099;
    let ptp = airplay::Ptp::listen(clock.clone(), me, here, (0, 0), speaker.ptp_port());
    let ptp = Arc::new(ptp.expect("ports for PTP here"));
    let alac = airplay::Format::ALAC.audio_format();
    let mut state = speaker.state();
    state.list_formats(alac);
    state.list_buffered(alac);
    state.ptp_port = Some(ptp.addresses().1.port());
    drop(state);
    let (stream, events) = AudioStream::connect_following(
        &speaker.device(),
        None,
        &Sender::new("Plays"),
        None,
        &|_| None,
        clock.clone(),
        &ptp,
    )
    .expect("connected to the fake");
    let buffered = airplay::Sound::buffered(airplay::Format::ALAC);
    assert_eq!(stream.sound(), buffered);
    (stream, events, ptp)
}

/// Play into `stream`, `speaker`'s, which says its `events`, telling `told`
/// what becomes of it, its first packet sent.
fn play_by(
    speaker: &FakeReceiver,
    stream: AudioStream,
    events: Receiver<ReceiverEvent>,
    told: mpsc::Sender<DeviceEvent>,
) -> AudioOutput {
    let mut output = AudioOutput::with_mixer(Mixer::new(48_000));
    output
        .play_to_speaker(
            stream,
            events,
            "airplay:s".into(),
            "S".into(),
            move |event| {
                let _ = told.send(event);
            },
        )
        .expect("playing through it");
    // The first packet goes at once, timing the rest from the clock's now.
    assert!(speaker.wait_for(|state| state.packets.contains_key(&66_150)));
    output
}

/// Let go of `output`, playing on `clock`: stepped on past every packet
/// it waits on, its thread sees it's to stop.
fn let_go(output: AudioOutput, clock: &network::clock::Clock) {
    clock.step(Duration::from_secs(3600));
    drop(output);
}

/// Step `clock` on from where it is by `by`, a tenth of a second at a
/// time, `speaker` given each packet due by then before the next: a few
/// at once, which no socket drops.
fn speak_for(
    speaker: &FakeReceiver,
    clock: &network::clock::Clock,
    played: &mut Duration,
    by: Duration,
) {
    let end = *played + by;
    while *played < end {
        let step = Duration::from_millis(100).min(end - *played);
        clock.step(step);
        *played += step;
        let last = (played.as_secs_f64() * 44_100.0 / 352.0) as u32;
        let time = 66_150 + last * 352;
        assert!(
            speaker.wait_for(|state| state.packets.contains_key(&time)),
            "at {played:?}"
        );
    }
}

#[test]
fn a_speaker_plays_the_mix_and_what_it_says_it_adds_holds_the_clock_back() {
    let speaker = FakeReceiver::start(Kind::OldSpeaker);
    // A second of its own, on top of AirPlay's second and a half.
    speaker.state().audio_latency = 44_100;
    let clock = network::clock::Clock::stepped(Instant::now());
    let (stream, events) = connect_by(&speaker, &clock);
    // On a time of its own, so none of it plays before the speaker does.
    let mixer = Mixer::on(48_000, Time::stepped(Instant::now()));
    let source = playing_in(&mixer, 0.25, 10.0);
    let mut output = AudioOutput::with_mixer(mixer.clone());
    let playing = output
        .play_to_speaker(stream, events, "airplay:old".into(), "Old".into(), |_| {})
        .cloned()
        .expect("playing through it");
    assert_eq!(playing.rate, 44_100);
    assert_eq!(mixer.sample_rate(), 44_100, "the speaker's rate");

    assert!(speaker.wait_for(|state| state.packets.contains_key(&66_150)));
    let mut played = Duration::ZERO;
    speak_for(&speaker, &clock, &mut played, Duration::from_millis(200));
    let heard = source.clock().at(clock.now());
    let samples = speaker.state().samples();
    let_go(output, &clock);
    // Sent from 10 s, 0.2 s ago, heard 2.5 s after it's sent.
    assert!(
        (heard - 7.7).abs() < 0.02,
        "the clock is at {heard}, not 2.5 s behind what's sent"
    );
    assert!(
        samples[..4000].iter().all(|&sample| sample == 0.25),
        "the mix, as it is: {:?}",
        &samples[..8]
    );
    assert!(
        speaker.wait_for(|state| state.closed == state.connections),
        "the stream ends with the output"
    );
    let state = speaker.state();
    assert!(
        state
            .requests
            .iter()
            .any(|request| request.method == "TEARDOWN"),
        "it's told the session ends"
    );
}

/// A speaker that takes ALAC gets the mix in it, frames that FFmpeg's
/// own decoder takes back to what was mixed, compressed for all but the
/// first.
#[test]
fn a_speaker_gets_the_mix_in_alac_that_ffmpeg_decodes() {
    let speaker = FakeReceiver::start(Kind::OldSpeaker);
    let (stream, events) = connect(&speaker);
    assert_eq!(stream.format(), airplay::Format::ALAC);
    let mixer = Mixer::new(48_000);
    tone_in(&mixer, 10.0);
    let mut output = AudioOutput::with_mixer(mixer.clone());
    output
        .play_to_speaker(stream, events, "airplay:old".into(), "Old".into(), |_| {})
        .expect("playing through it");
    assert!(speaker.wait_for(|state| state.packets.len() >= 40));
    drop(output);

    let state = speaker.state();
    let frames: Vec<Vec<u8>> = state
        .packets
        .values()
        .map(|packet| packet.frame.clone())
        .collect();
    let mixed = state.samples();
    assert!(
        mixed.iter().any(|&sample| sample > 0.25),
        "the tone, loud: {:?}",
        &mixed[mixed.len() - 8..]
    );
    let compressed = frames.iter().filter(|frame| frame.len() < 1000).count();
    assert!(
        compressed >= frames.len() - 1,
        "{compressed} of {}",
        frames.len()
    );
    assert_eq!(decoded_by_ffmpeg(&frames), mixed);
}

/// A speaker that lists `format` alone gets the mix in it, coded here a
/// packet of its frames at a time, heard as much later as the encoder
/// holds it back.
fn a_speaker_that_lists_alone_gets_the_mix_in(format: airplay::Format) {
    let speaker = FakeReceiver::start(Kind::Speaker);
    speaker.state().list_formats(format.audio_format());
    let (stream, events) = AudioStream::connect_from(
        &speaker.device(),
        None,
        &Sender::new("Plays"),
        None,
        &crate::speaker_encoders::encoder,
        &|| None,
    )
    .expect("connected to the fake");
    assert_eq!(stream.format(), format);
    let buffer = Duration::from_secs_f64(1.5);
    assert!(stream.latency() > buffer, "and the encoder's delay");
    let mixer = Mixer::new(48_000);
    tone_in(&mixer, 10.0);
    let mut output = AudioOutput::with_mixer(mixer.clone());
    output
        .play_to_speaker(stream, events, "airplay:s".into(), "S".into(), |_| {})
        .expect("playing through it");
    assert!(speaker.wait_for(|state| state.packets.len() >= 10));
    drop(output);

    let state = speaker.state();
    let times: Vec<u32> = state.packets.keys().copied().collect();
    let frames = format.frames() as u32;
    assert!(
        times.windows(2).all(|pair| pair[1] - pair[0] == frames),
        "{format}: {times:?}"
    );
    assert!(state.packets.values().all(|packet| packet.format == format));
    assert!(
        state
            .packets
            .values()
            .any(|packet| packet.frame.len() > 100),
        "{format}: the tone, coded"
    );
}

/// On macOS and Linux, a speaker that lists AAC-LC alone gets the mix in
/// it.
#[test]
fn a_speaker_that_lists_aac_lc_alone_gets_the_mix_in_it() {
    a_speaker_that_lists_alone_gets_the_mix_in(airplay::Format::AAC_LC);
}

/// On macOS, a speaker that lists AAC-ELD alone gets the mix in it.
#[cfg(target_os = "macos")]
#[test]
fn a_speaker_that_lists_aac_eld_alone_gets_the_mix_in_it() {
    a_speaker_that_lists_alone_gets_the_mix_in(airplay::Format::AAC_ELD);
}

/// A speaker that takes ALAC buffered gets the mix so: over TCP, played
/// from a time on its PTP clock, which a follower here follows.
#[test]
fn a_speaker_that_buffers_gets_the_mix_buffered() {
    let speaker = FakeReceiver::start(Kind::Speaker);
    let clock = network::clock::Clock::system();
    let (stream, events, _ptp) = connect_buffered(&speaker, &clock);
    let mixer = Mixer::new(44_100);
    tone_in(&mixer, 10.0);
    let mut output = AudioOutput::with_mixer(mixer.clone());
    output
        .play_to_speaker(stream, events, "airplay:s".into(), "S".into(), |_| {})
        .expect("playing through it");
    assert!(speaker.wait_for(|state| state.packets.len() + state.unnamed.len() >= 10));
    drop(output);

    let state = speaker.state();
    assert!(state.unnamed.is_empty(), "SSRCs that name no format");
    let anchored = |request: &airplay::fake::Received| request.method == "SETRATEANCHORTIME";
    assert!(state.requests.iter().any(anchored), "told when to play");
    assert!(
        state
            .packets
            .values()
            .any(|packet| packet.samples.iter().any(|sample| sample.abs() > 0.01)),
        "the tone"
    );
}

/// One that takes no more of it, as one that lost its power, isn't waited
/// on to let go of the output, which isn't told it was lost.
#[test]
fn an_output_is_let_go_of_though_its_speaker_takes_no_more_sound() {
    let clock = network::clock::Clock::stepped(Instant::now());
    let speaker = FakeReceiver::start_with_clock(Kind::Speaker, clock.clone());
    let (stream, events, _ptp) = connect_buffered(&speaker, &clock);
    let (told, hears) = mpsc::channel();
    let output = play_by(&speaker, stream, events, told);
    speaker.state().sound_held = true;
    // All it sends is due, till there's no more room for it.
    let_go(output, &clock);
    speaker.state().sound_held = false;
    let lost = |event: DeviceEvent| matches!(event, DeviceEvent::Lost);
    assert!(!hears.try_iter().any(lost));
}

/// A speaker that lists ALAC or PCM, 24-bit stereo at 48 kHz, gets the
/// mix in it: the mixer at 48 kHz, finer than 16 bits; in PCM, three bytes
/// a sample, and in ALAC, fewer.
#[test]
fn a_speaker_that_lists_48_khz_24_bit_gets_the_mix_in_it() {
    for name in ["ALAC/48000/24/2", "PCM/48000/24/2"] {
        let format = airplay::Format::from_name(name).unwrap();
        let speaker = FakeReceiver::start(Kind::Speaker);
        speaker
            .state()
            .list_formats(format.audio_format() | airplay::Format::ALAC.audio_format());
        let (stream, events) = connect(&speaker);
        assert_eq!(stream.format(), format);
        let mixer = Mixer::new(44_100);
        tone_in(&mixer, 10.0);
        let mut output = AudioOutput::with_mixer(mixer.clone());
        let playing = output
            .play_to_speaker(stream, events, "airplay:s".into(), "S".into(), |_| {})
            .expect("playing through it")
            .clone();
        assert_eq!((playing.rate, playing.channels), (48_000, 2), "{name}");
        assert!(speaker.wait_for(|state| state.packets.len() >= 40));
        drop(output);

        let state = speaker.state();
        let pcm = 352 * 2 * 3;
        let lengths: Vec<usize> = state.packets.values().map(|p| p.frame.len()).collect();
        match format.codec() {
            airplay::Codec::Pcm => assert!(lengths.iter().all(|&length| length == pcm)),
            _ => assert!(lengths.iter().all(|&length| length < pcm), "{lengths:?}"),
        }
        let mixed = state.samples();
        assert!(
            mixed.iter().any(|&sample| sample > 0.25),
            "{name}: the tone, loud"
        );
        assert!(
            mixed
                .iter()
                .any(|&sample| (sample * 32_768.0).fract() != 0.0),
            "{name}: finer than 16 bits"
        );
    }
}

/// A speaker that plays ten seconds without an error is said to have
/// settled, once; not before.
#[test]
fn a_speaker_settles_once_after_ten_seconds_of_sound() {
    let speaker = FakeReceiver::start(Kind::Speaker);
    let clock = network::clock::Clock::stepped(Instant::now());
    let (told, heard) = mpsc::channel();
    let output = speaking_by(&speaker, &clock, told);
    let mut played = Duration::ZERO;
    speak_for(&speaker, &clock, &mut played, Duration::from_millis(9_900));
    assert_eq!(heard.try_recv(), Err(mpsc::TryRecvError::Empty), "not yet");
    speak_for(&speaker, &clock, &mut played, Duration::from_millis(200));
    assert_eq!(heard.recv(), Ok(DeviceEvent::Settled));
    speak_for(&speaker, &clock, &mut played, Duration::from_secs(1));
    let_go(output, &clock);
    assert_eq!(heard.try_iter().collect::<Vec<_>>(), [], "once");
}

/// One lost before then is lost, and never settles.
#[test]
fn a_speaker_lost_before_ten_seconds_never_settles() {
    let speaker = FakeReceiver::start(Kind::Speaker);
    let clock = network::clock::Clock::stepped(Instant::now());
    let (told, heard) = mpsc::channel();
    let (stream, mut said) = connect_by(&speaker, &clock);
    let (says, events) = network::events::events();
    let output = play_by(&speaker, stream, events, told);
    let mut played = Duration::ZERO;
    speak_for(&speaker, &clock, &mut played, Duration::from_secs(5));
    speaker.end_session();
    // Its thread is told before the clock moves on, and sees so as the next
    // packet's due: moved on first, it'd wait for the one after.
    let gone = futures::executor::block_on(said.next());
    assert!(matches!(gone, Some(ReceiverEvent::Gone)), "{gone:?}");
    assert!(says.send(ReceiverEvent::Gone));
    clock.step(Duration::from_millis(100));
    assert_eq!(heard.recv(), Ok(DeviceEvent::Lost));
    let_go(output, &clock);
    assert_eq!(
        heard.try_iter().collect::<Vec<_>>(),
        [],
        "lost, not settled"
    );
}

#[test]
fn a_speaker_going_away_is_heard_and_one_let_go_is_not() {
    let speaker = FakeReceiver::start(Kind::Speaker);
    let (stream, events) = connect(&speaker);
    let mut output = AudioOutput::with_mixer(Mixer::new(48_000));
    let (told, heard) = mpsc::channel();
    output
        .play_to_speaker(
            stream,
            events,
            "airplay:s".into(),
            "S".into(),
            move |event| {
                let _ = told.send(event);
            },
        )
        .expect("playing through it");
    // On the event connection too, which the session's end comes by.
    assert!(speaker.wait_for(|state| { !state.packets.is_empty() && state.event_reply.is_some() }));
    speaker.end_session();
    assert_eq!(heard.recv(), Ok(DeviceEvent::Lost));

    let again = FakeReceiver::start(Kind::Speaker);
    let (stream, events) = connect(&again);
    let (told, heard) = mpsc::channel();
    output
        .play_to_speaker(
            stream,
            events,
            "airplay:s".into(),
            "S".into(),
            move |event| {
                let _ = told.send(event);
            },
        )
        .expect("playing through it");
    assert!(again.wait_for(|state| !state.packets.is_empty()));
    output.play_nowhere();
    assert!(output.playing().is_none());
    // Its thread is done with, and what it was told to call with it.
    assert_eq!(
        heard.try_recv(),
        Err(mpsc::TryRecvError::Disconnected),
        "let go, it isn't lost"
    );
}

/// Played nowhere on a time the test steps, a mixer plays as far as the
/// test moves that time on, which mixes it then, and no further. Once
/// its output is gone, the test mixes none of it.
#[test]
fn played_nowhere_on_a_time_a_test_steps_it_plays_as_the_test_mixes_it() {
    let time = Time::stepped(Instant::now());
    let mixing = mixer(time.clone());
    let output = AudioOutput::with_mixer(mixing.clone());
    let source = playing_in(&mixing, 0.25, 10.0);
    let queued = || source.queued().1;
    assert_eq!(queued(), 2.0);
    // Stepped, but not yet mixed: no thread mixes it.
    time.step(Duration::from_millis(30));
    assert_eq!(queued(), 2.0);
    mixing.mix_driven(Duration::from_millis(30));
    assert!((queued() - 1.97).abs() < 1e-9, "{} s left", queued());

    drop(output);
    time.step(Duration::from_millis(30));
    mixing.mix_driven(Duration::from_millis(30));
    assert!((queued() - 1.97).abs() < 1e-9, "{} s left", queued());
}

/// A mixer on a time the test steps is the test's to mix as soon as it's
/// made: the thread that makes its output, as the app's does, can start
/// after the test moved that time on. One on the system's time isn't.
#[test]
fn a_mixer_on_a_time_a_test_steps_is_mixed_before_its_output_is_made() {
    let left = |time: Time| {
        let mixing = mixer(time);
        let source = playing_in(&mixing, 0.25, 10.0);
        assert_eq!(source.queued().1, 2.0);
        mixing.mix_driven(Duration::from_millis(30));
        source.queued().1
    };
    let stepped = left(Time::stepped(Instant::now()));
    assert!((stepped - 1.97).abs() < 1e-9, "{stepped} s left");
    assert_eq!(left(Time::System), 2.0);
}

/// Played nowhere on the system's time, an output sleeps while nothing
/// plays, mixing nothing, rung or not. A player starting wakes it, and it
/// plays the sound queued; paused, it sleeps again. Stopped as it sleeps,
/// it stops at once.
#[test]
fn played_nowhere_it_sleeps_while_nothing_plays() {
    let mixing = Mixer::new(48_000);
    let source = playing_in(&mixing, 0.25, 10.0);
    mixing.set_playing(&source, false);
    let queued = || source.queued().1;
    let output = AudioOutput::with_mixer(mixing.clone());
    until(|| mixing.asleep());
    let naps = mixing.naps();
    mixing.ring();
    until(|| mixing.naps() > naps);
    assert!(mixing.asleep(), "asleep again");
    assert_eq!(queued(), 2.0, "mixed as nothing played");

    mixing.set_playing(&source, true);
    until(|| !mixing.asleep());
    source.wait_queued_below(2.0);
    mixing.set_playing(&source, false);
    until(|| mixing.asleep());
    drop(output);
    assert!(!mixing.asleep(), "stopped");
}

#[test]
fn bluetooth_as_windows_and_alsa_describe_it() {
    let described = |interface, driver: &str| {
        let description = cpal::DeviceDescriptionBuilder::new("Radio")
            .interface_type(interface)
            .driver(driver)
            .build();
        described_bluetooth(&description)
    };
    assert!(described(InterfaceType::Bluetooth, "wasapi"), "Windows");
    assert!(
        described(
            InterfaceType::Unknown,
            "bluealsa:DEV=00:00:5E:00:53:01,PROFILE=a2dp"
        ),
        "BlueALSA"
    );
    assert!(described(InterfaceType::Unknown, "bluealsa"));
    assert!(!described(InterfaceType::BuiltIn, "wasapi"));
    assert!(!described(InterfaceType::Usb, "wasapi"));
    assert!(!described(InterfaceType::Unknown, "hw:CARD=PCH,DEV=0"));
    assert!(
        !described(InterfaceType::Unknown, "pipewire"),
        "whatever's behind it"
    );
}

/// Needs the machine's own audio outputs: `cargo test -- --ignored`.
#[test]
#[ignore = "plays through this machine's audio outputs"]
fn plays_through_the_devices_here() {
    let devices = devices();
    eprintln!("outputs: {devices:#?}");
    let mixer = mixer(Time::System);
    let mut output = AudioOutput::with_mixer(mixer.clone());
    let playing = output
        .play_through(None, |_| {})
        .cloned()
        .expect("a default output");
    eprintln!("default: {playing:?}");
    assert_eq!(mixer.sample_rate(), playing.rate);
    for device in &devices {
        assert!(is_connected(Some(&device.id)), "{device:?} by its id");
        let latency = find(Some(&device.id)).map(|device| stream_latency(&device));
        eprintln!("{}: {latency:?} frames of stream latency", device.name);
        match output.play_through(Some(&device.id), |_| {}).cloned() {
            Ok(playing) => {
                assert_eq!(playing.id.as_deref(), Some(device.id.as_str()));
                assert_eq!(mixer.sample_rate(), playing.rate);
            }
            Err(err) => eprintln!("{}: {err}", device.name),
        }
    }
    let gone = output.play_through(Some("coreaudio:no-such-device"), |_| {});
    assert!(matches!(gone, Err(OpenError::Missing)), "{gone:?}");
    assert!(output.playing().is_none());
}

/// A device asking for more at once than the callback mixes at a time is
/// filled whole, a part at a time, each heard after the one before.
#[test]
fn a_device_asking_for_more_than_is_mixed_at_once_is_filled_whole() {
    let mixer = Mixer::new(48_000);
    let source = playing_in(&mixer, 0.25, 10.0);
    // A tenth of a second at a time, twice over and a part, into four
    // channels.
    let mut mix = vec![0.0f32; 4_800 * SOURCE_CHANNELS];
    let mut out = vec![1.0f32; 10_000 * 4];
    fill(&mut out, 4, &mut mix, &mixer, 0.5, 48_000.0);
    for frame in out.as_chunks::<4>().0 {
        assert_eq!(frame, &[0.25, 0.25, 0.0, 0.0]);
    }
    // What it starts with is heard half a second from now.
    let now = source.clock().now();
    assert!((now - 9.5).abs() < 0.05, "at {now}");

    // The part left took no more than it filled: the next goes on from
    // where it ended.
    fill(&mut out, 4, &mut mix, &mixer, 0.5, 48_000.0);
    let now = source.clock().now();
    let next = 9.5 + 10_000.0 / 48_000.0;
    assert!((now - next).abs() < 0.02, "then at {now}, not {next}");
}

/// What the output logs on this thread while `run` runs, each with its
/// level.
fn logged(run: impl FnOnce()) -> Vec<(log::Level, String)> {
    static SET: OnceLock<bool> = OnceLock::new();
    let set = SET.get_or_init(|| {
        let set = log::set_logger(&Keeper).is_ok();
        log::set_max_level(log::LevelFilter::Trace);
        set
    });
    assert!(set, "another logger was set");
    KEPT.with_borrow_mut(|kept| *kept = Some(Vec::new()));
    run();
    KEPT.with_borrow_mut(|kept| kept.take().unwrap_or_default())
}

thread_local! {
    /// What the output logged on this thread, while it's kept.
    static KEPT: RefCell<Option<Vec<(log::Level, String)>>> = const { RefCell::new(None) };
}

struct Keeper;

impl log::Log for Keeper {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.target() == module_path!().trim_end_matches("::tests")
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            KEPT.with_borrow_mut(|kept| {
                if let Some(kept) = kept {
                    kept.push((record.level(), record.args().to_string()));
                }
            });
        }
    }

    fn flush(&self) {}
}

/// An error cpal goes on from is said once, as a warning. Said again, it
/// is logged at debug only, and how many there were is said as the stream
/// lets go of its error handler, as it closes.
#[test]
fn a_stream_error_said_again_is_said_once_and_counted_as_the_stream_closes() {
    let said = logged(|| {
        let mut on_error = on_stream_error(|_| panic!("no device changed"));
        for _ in 0..3 {
            on_error(cpal::Error::with_message(
                ErrorKind::BackendError,
                "ALSA function 'snd_pcm_avail_delay' failed with error 'I/O error (5)'",
            ));
        }
    });
    let levels: Vec<_> = said.iter().map(|(level, _)| *level).collect();
    assert_eq!(
        levels,
        [
            log::Level::Warn,
            log::Level::Debug,
            log::Level::Debug,
            log::Level::Info
        ],
        "{said:?}"
    );
    assert!(said[0].1.contains("I/O error (5)"), "{said:?}");
    assert!(said[3].1.contains("3 errors"), "{said:?}");
}

/// A device changed or lost is told each time, and said as a warning when
/// lost. Neither is one of the stream's errors: the one error after them
/// is said as a warning, and no count follows.
#[test]
fn a_device_changed_or_lost_is_told_each_time() {
    let (told, events) = mpsc::channel();
    let said = logged(|| {
        let mut on_error = on_stream_error(move |event| told.send(event).unwrap());
        on_error(ErrorKind::DeviceChanged.into());
        on_error(ErrorKind::DeviceNotAvailable.into());
        on_error(ErrorKind::StreamInvalidated.into());
        on_error(ErrorKind::BackendError.into());
    });
    assert_eq!(
        events.try_iter().collect::<Vec<_>>(),
        [DeviceEvent::Followed, DeviceEvent::Lost, DeviceEvent::Lost]
    );
    let said: Vec<_> = said
        .iter()
        .map(|(level, text)| (*level, text.split(':').next().unwrap_or_default()))
        .collect();
    assert_eq!(
        said,
        [
            (log::Level::Warn, "audio output lost"),
            (log::Level::Warn, "audio output lost"),
            (log::Level::Warn, "audio stream error"),
        ]
    );
}

/// A speaker played through is told what plays through its output: what
/// that was as it opened, at once, then each change, once.
#[test]
fn a_speaker_is_told_what_plays_through_its_output() {
    let speaker = FakeReceiver::start(Kind::OldSpeaker);
    let (stream, events) = connect(&speaker);
    let song = |title: &str| airplay::NowPlaying {
        title: title.into(),
        playing: true,
        ..airplay::NowPlaying::default()
    };
    let mut output = AudioOutput::with_mixer(Mixer::new(48_000));
    output.show(Some(song("Before")));
    output.show(Some(song("First")));
    output
        .play_to_speaker(stream, events, "airplay:old".into(), "Old".into(), |_| {})
        .expect("playing through it");
    let titles = |state: &airplay::fake::State| -> Vec<String> {
        let titles = state.shown.iter().filter_map(|shown| shown.item(b"minm"));
        titles.map(str::to_owned).collect()
    };
    assert!(speaker.wait_for(|state| titles(state) == ["First"]));
    output.show(Some(song("Second")));
    assert!(speaker.wait_for(|state| titles(state) == ["First", "Second"]));
    // Told the same, it's told nothing, as packets go on.
    output.show(Some(song("Second")));
    let sent = speaker.state().packets.len();
    assert!(speaker.wait_for(|state| state.packets.len() > sent + 5));
    assert_eq!(titles(&speaker.state()), ["First", "Second"]);
    drop(output);
}

/// The streams whose speakers a test's remote control answers.
#[derive(Default)]
struct Listening(parking_lot::Mutex<Streams>);

impl StreamsKeeper for Listening {
    fn with<T>(&self, act: impl FnOnce(&mut Streams) -> T) -> T {
        act(&mut self.0.lock())
    }
}

/// A remote control of a test's own.
fn remote() -> Remote {
    Remote::start_at(Ipv4Addr::LOCALHOST, Arc::<Listening>::default()).unwrap()
}

/// What a speaker asks for by its own buttons is told as it asks, while
/// the output plays through it.
#[test]
fn what_a_speaker_asks_for_is_told() {
    let speaker = FakeReceiver::start(Kind::Speaker);
    let remote = Arc::new(remote());
    let sender = Sender::new("Plays").with_remote(Arc::clone(&remote));
    let (stream, events) = AudioStream::connect(&speaker.device(), None, &sender).unwrap();
    let (told, heard) = mpsc::channel();
    let mut output = AudioOutput::with_mixer(Mixer::new(48_000));
    output
        .play_to_speaker(
            stream,
            events,
            "airplay:speaker".into(),
            "Speaker".into(),
            move |event| {
                let _ = told.send(event);
            },
        )
        .expect("playing through it");
    assert_eq!(speaker.press(remote.port(), "pause").unwrap(), 204);
    let asked = heard.iter().find(|event| *event != DeviceEvent::Settled);
    assert_eq!(asked, Some(DeviceEvent::Asked(airplay::Command::Pause)));
    drop(output);
}

/// The volume a speaker is set to on the speaker itself is told where the
/// speaker leaves it to us, and not where the speaker does it itself.
#[test]
fn the_volume_a_speaker_leaves_to_us_is_told() {
    for (leaves, told_first) in [
        (true, DeviceEvent::Volume(0.5)),
        (false, DeviceEvent::Asked(airplay::Command::Pause)),
    ] {
        let speaker = FakeReceiver::start(Kind::Speaker);
        let remote = Arc::new(remote());
        let sender = Sender::new("Plays").with_remote(Arc::clone(&remote));
        let mut device = speaker.device();
        device.leaves.volume = leaves;
        let (stream, events) = AudioStream::connect(&device, None, &sender).unwrap();
        let (told, heard) = mpsc::channel();
        let mut output = AudioOutput::with_mixer(Mixer::new(48_000));
        output
            .play_to_speaker(
                stream,
                events,
                "airplay:speaker".into(),
                "Speaker".into(),
                move |event| {
                    let _ = told.send(event);
                },
            )
            .expect("playing through it");
        let volume = "setproperty?dmcp.device-volume=-15.0000";
        assert_eq!(speaker.press(remote.port(), volume).unwrap(), 204);
        assert_eq!(speaker.press(remote.port(), "pause").unwrap(), 204);
        let first = heard.iter().find(|event| *event != DeviceEvent::Settled);
        assert_eq!(first, Some(told_first));
        drop(output);
    }
}

/// Told what plays by a speaker that turns it down, an output plays on.
#[test]
fn a_speaker_that_turns_what_plays_down_plays_on() {
    let speaker = FakeReceiver::start(Kind::OldSpeaker);
    speaker.state().refuse_shown = vec!["application/x-dmap-tagged", "text/parameters"];
    let (stream, events) = connect(&speaker);
    let mut output = AudioOutput::with_mixer(Mixer::new(48_000));
    output
        .play_to_speaker(stream, events, "airplay:old".into(), "Old".into(), |_| {})
        .expect("playing through it");
    output.show(Some(airplay::NowPlaying {
        title: "Song".into(),
        ..airplay::NowPlaying::default()
    }));
    let listed = |state: &airplay::fake::State| {
        let dmap = |request: &&airplay::fake::Received| {
            request.header("Content-Type") == Some("application/x-dmap-tagged")
        };
        state.requests.iter().filter(dmap).count()
    };
    assert!(speaker.wait_for(|state| listed(state) == 1));
    let sent = speaker.state().packets.len();
    assert!(speaker.wait_for(|state| state.packets.len() > sent + 5));
    assert!(speaker.state().shown.is_empty());
    drop(output);
}
