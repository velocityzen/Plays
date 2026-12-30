use std::io::Read;
use std::net::{Ipv4Addr, Shutdown, TcpListener};

use super::*;
use crate::fake::{FakeReceiver, Kind, Packet, Received, Shown};
use crate::now_playing::Artwork;
use crate::ptp::NetworkTime;
use crate::rtp::FRAMES_PER_PACKET;

#[test]
fn volume_goes_from_minus_30_db_to_0_and_silence_is_minus_144() {
    assert_eq!(volume_db(1.0, false), 0.0);
    assert_eq!(volume_db(0.5, false), -15.0);
    assert_eq!(volume_db(0.0, false), -144.0);
    assert_eq!(volume_db(0.8, true), -144.0);
    assert_eq!(volume_from_db(-15.0), 0.5);
    assert_eq!(volume_from_db(-144.0), 0.0);
}

#[test]
fn frames_are_timed_past_days_of_sound() {
    for rate in [44_100, 48_000] {
        assert_eq!(frames(0, rate), Duration::ZERO);
        assert_eq!(frames(1, rate).as_nanos(), 1_000_000_000 / u128::from(rate));
        for hours in [1, 25, 5 * 24, 365 * 24] {
            let played = frames(hours * 3600 * u64::from(rate), rate);
            assert_eq!(played, Duration::from_secs(hours * 3600), "{hours} hours");
        }
        for n in [(1 << 32) + 1, 19_000_000_001, 1 << 50] {
            let nanos = u128::from(n) * 1_000_000_000 / u128::from(rate);
            assert_eq!(frames(n, rate).as_nanos(), nanos, "{n} at {rate} Hz");
        }
    }
}

/// Samples are scaled as a speaker set to that volume plays, and to none at
/// all where it's silent: -144 dB would still be heard as noise in 24 bits.
#[test]
fn samples_are_scaled_by_the_volumes_db() {
    assert_eq!(gain(1.0), 1.0);
    assert!((gain(1.0 / 3.0) - 0.1).abs() < 1e-6, "20 dB down");
    assert_eq!(gain(0.0), 0.0);
}

/// Packets kept to send again, from `first` on, each its header alone.
fn backlog(first: u16, count: u16) -> VecDeque<(u16, Vec<u8>)> {
    (0..count)
        .map(|i| first.wrapping_add(i))
        .map(|seq| (seq, rtp::audio_header(false, seq, 0, 0).to_vec()))
        .collect()
}

/// The sequence numbers of the packets `resends_for` gives.
fn seqs(resent: &[Vec<u8>]) -> Vec<u16> {
    resent
        .iter()
        .map(|packet| {
            let original = rtp::receiver::resent(packet).unwrap();
            rtp::receiver::audio(original).unwrap().0
        })
        .collect()
}

const RECEIVER: [u8; 4] = [192, 168, 1, 20];

fn from_receiver() -> SocketAddr {
    (RECEIVER, 6001).into()
}

fn ask(backlog: &VecDeque<(u16, Vec<u8>)>, first: u16, count: u16) -> Vec<u16> {
    let request = rtp::receiver::resend_request(first, count);
    seqs(&resends_for(
        backlog,
        RECEIVER.into(),
        from_receiver(),
        &request,
    ))
}

#[test]
fn only_the_receiver_is_sent_packets_again() {
    let kept = backlog(100, 10);
    let request = rtp::receiver::resend_request(102, 2);
    let stranger = "192.168.1.99:6001".parse().unwrap();
    assert!(resends_for(&kept, RECEIVER.into(), stranger, &request).is_empty());
    assert_eq!(ask(&kept, 102, 2), [102, 103]);
    assert!(resends_for(&kept, RECEIVER.into(), from_receiver(), b"nonsense").is_empty());
}

/// However much is asked at once, as by a speaker gone wrong, only so much
/// is answered before its next packet goes.
#[test]
fn a_speaker_that_asks_without_end_does_not_hold_up_its_sound() {
    let [ours, speaker, other] =
        std::array::from_fn(|_| UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap());
    let request = rtp::receiver::resend_request(102, 1);
    let mut buffer = [0; 64];
    for _ in 0..3 * MAX_ASKED {
        speaker
            .send_to(&request, ours.local_addr().unwrap())
            .unwrap();
    }
    // Once what's sent after them is here, so are they.
    speaker
        .send_to(b"last", other.local_addr().unwrap())
        .unwrap();
    other.recv_from(&mut buffer).unwrap();

    send_again(&ours, &backlog(100, 10), Ipv4Addr::LOCALHOST.into());
    ours.send_to(b"end", speaker.local_addr().unwrap()).unwrap();
    let answers = std::iter::from_fn(|| {
        let (n, _) = speaker.recv_from(&mut buffer).unwrap();
        (&buffer[..n] != b"end").then(|| buffer[..n].to_vec())
    });
    assert_eq!(seqs(&answers.collect::<Vec<_>>()), [102; MAX_ASKED]);
}

#[test]
fn a_request_for_every_packet_gets_at_most_those_kept_in_order() {
    let kept = backlog(64_000, BACKLOG as u16);
    let all: Vec<u16> = kept.iter().map(|(seq, _)| *seq).collect();
    assert_eq!(ask(&kept, 64_000, u16::MAX), all);
    assert_eq!(ask(&kept, 0, u16::MAX), all, "from wherever it starts");
    assert_eq!(
        ask(&kept, 63_990, 15),
        [64_000, 64_001, 64_002, 64_003, 64_004]
    );
    assert_eq!(ask(&kept, 64_999, 0), [] as [u16; 0]);
    assert_eq!(ask(&kept, 63_000, 10), [] as [u16; 0], "long gone");
    assert_eq!(ask(&kept, 2000, 10), [] as [u16; 0], "not yet sent");
}

#[test]
fn sequence_numbers_wrap_around() {
    let kept = backlog(65_530, 10);
    assert_eq!(ask(&kept, 65_534, 4), [65_534, 65_535, 0, 1]);
    assert_eq!(ask(&kept, 2, 5), [2, 3]);
    assert_eq!(ask(&kept, 65_535, 1), [65_535]);
}

#[test]
fn the_sounds_key_is_wrapped_for_the_airport_or_for_a_fake_here() {
    let real = "192.168.1.20:5000".parse().unwrap();
    assert_eq!(speaker_key(real), PublicKey::airport());
    let fake = crate::fake::FakeReceiver::start(crate::fake::Kind::EncryptedSpeaker);
    let address = fake.device().addresses[0];
    assert_eq!(
        speaker_key(address),
        *crate::rsa::PrivateKey::fake().public()
    );
    drop(fake);
    assert_eq!(speaker_key(address), PublicKey::airport());
}

/// Silence, `packets` packets of it.
fn silence(packets: usize) -> Vec<f32> {
    vec![0.0; packets * FRAMES_PER_PACKET * CHANNELS]
}

/// However long it plays, only the last packets are kept to send again.
#[test]
fn no_more_packets_are_kept_than_may_be_asked_for() {
    let (_fake, mut stream, clock) = speaking_to(Kind::Speaker, |_| {});
    write_as_due(&mut stream, &clock, &silence(BACKLOG + 5));
    assert_eq!(stream.kept(), BACKLOG);
}

/// A writer held up past when packets were due sends them at once,
/// waiting for none: it catches up rather than holding the sound back.
/// Written on the test's thread, any wait would be for good.
#[test]
fn a_writer_behind_its_time_sends_what_is_past_due_at_once() {
    let start = Instant::now();
    let clock = Clock::stepped(start);
    let fake = FakeReceiver::start_with_clock(Kind::Speaker, clock.clone());
    let (mut stream, _events) = AudioStream::connect_with_clock(
        &fake.device(),
        None,
        &Sender::new("Plays test"),
        None,
        &|_| None,
        clock.clone(),
    )
    .unwrap();
    assert_eq!(stream.clock().now(), start, "the clock it was given");
    stream.write(&silence(1)).unwrap();
    assert!(fake.wait_for(|state| state.packets.len() == 1));
    // Held up till four more were due.
    let behind = start + frames(4 * FRAMES_PER_PACKET as u64, 44_100);
    clock.step(behind - start);
    stream.write(&silence(4)).unwrap();
    assert!(fake.wait_for(|state| state.packets.len() == 5));
    let came: Vec<Instant> = fake
        .state()
        .packets
        .values()
        .map(|packet| packet.at)
        .collect();
    assert_eq!(came, [start, behind, behind, behind, behind]);
    stream.stop();
}

/// What a speaker lists comes buffered first, then in realtime, the best
/// format first; from a start, that and those below it.
#[test]
fn buffered_comes_before_realtime_of_each_format_listed() {
    let listed = sounds(
        &[Format::PCM, Format::ALAC],
        &[Format::ALAC, Format::AAC_LC],
    );
    assert_eq!(
        listed,
        [
            Sound::buffered(Format::ALAC),
            Sound::realtime(Format::ALAC),
            Sound::realtime(Format::PCM),
            Sound::buffered(Format::AAC_LC),
        ]
    );
    let paired: Vec<(Sound, ())> = listed.iter().map(|sound| (*sound, ())).collect();
    let from = starting_at(paired.clone(), Some(Sound::realtime(Format::ALAC)));
    assert_eq!(from.len(), 3, "buffered ALAC left out");
    assert_eq!(from[0].0, Sound::realtime(Format::ALAC));
    // From below all it lists, from its best.
    let below = Sound::realtime(*Format::ALL.last().unwrap());
    assert_eq!(starting_at(paired, Some(below)).len(), 4);
}

/// A follower's clock identity.
fn me() -> crate::ptp::ClockId {
    crate::ptp::clock_id("02:00:00:00:00:99").unwrap()
}

/// A speaker that lists `realtime` and `buffered` formats, its PTP clock
/// said to a follower here; and the clock both go by, from now.
fn buffering(realtime: u64, buffered: u64) -> (FakeReceiver, Clock, Arc<Ptp>) {
    let clock = Clock::stepped(Instant::now());
    let fake = FakeReceiver::start_with_clock(Kind::Speaker, clock.clone());
    let here = std::net::Ipv4Addr::LOCALHOST.into();
    let ptp = Ptp::listen(clock.clone(), me(), here, (0, 0), fake.ptp_port()).unwrap();
    let ptp = Arc::new(ptp);
    let mut state = fake.state();
    state.list_formats(realtime);
    state.list_buffered(buffered);
    state.ptp_port = Some(ptp.addresses().1.port());
    drop(state);
    (fake, clock, ptp)
}

fn connect(
    device: &Device,
    clock: &Clock,
    ptp: &Arc<Ptp>,
) -> (AudioStream, network::events::Receiver<Event>) {
    let sender = Sender::new("Plays test");
    AudioStream::connect_following(device, None, &sender, None, &|_| None, clock.clone(), ptp)
        .unwrap()
}

/// The requests it was sent with `method`, each's property list.
fn sent(fake: &FakeReceiver, method: &str) -> Vec<Value> {
    fake.state()
        .requests
        .iter()
        .filter(|request| request.method == method)
        .map(|request| crate::property_list::read(&request.body).unwrap())
        .collect()
}

/// `dictionary`'s `key`, a 64-bit number, written as the `i64` of its
/// bits if it's past one.
fn bits(dictionary: &Value, key: &str) -> Option<u64> {
    let value = dictionary.as_dictionary()?.get(key)?;
    value.as_signed_integer().map(|n| n as u64)
}

/// Its sessions' and streams' SETUPs, in order.
fn setups(fake: &FakeReceiver) -> (Vec<Dictionary>, Vec<Dictionary>) {
    sent(fake, "SETUP")
        .into_iter()
        .map(|setup| setup.into_dictionary().unwrap())
        .partition(|setup| !setup.contains_key("streams"))
}

fn stream_of(setup: &Dictionary) -> &Dictionary {
    setup["streams"].as_array().unwrap()[0]
        .as_dictionary()
        .unwrap()
}

/// Stereo samples, each frame unlike the next, each 16-bit.
fn tone(packets: usize) -> Vec<f32> {
    (0..packets * FRAMES_PER_PACKET)
        .flat_map(|i| {
            let sample = (i as f32 - 400.0) / 32_768.0;
            [sample, -sample]
        })
        .collect()
}

/// Write `samples` a packet at a time, each as it's due from now.
fn write_as_due(stream: &mut AudioStream, clock: &Clock, samples: &[f32]) {
    let start = clock.now();
    for (packet, samples) in samples.chunks(FRAMES_PER_PACKET * CHANNELS).enumerate() {
        let due = start + frames((packet * FRAMES_PER_PACKET) as u64, 44_100);
        clock.step(due.saturating_duration_since(clock.now()));
        stream.write(samples).unwrap();
    }
}

/// Wait for `count` buffered packets, named or not, and check each was
/// named by its SSRC: one that names no format is dropped, and would
/// never come.
fn wait_for_named(fake: &FakeReceiver, count: usize) {
    assert!(fake.wait_for(|state| state.packets.len() + state.unnamed.len() >= count));
    assert_eq!(fake.state().unnamed, [], "SSRCs that name no format");
}

/// A speaker that takes ALAC buffered gets it so: its session timed by
/// PTP, the speaker told we follow its clock, which is woken, and the
/// stream's packets over TCP, each named ALAC by its SSRC, played from a
/// second and a half on its clock after the first goes.
#[test]
fn a_speaker_that_buffers_gets_sound_from_a_time_on_its_clock() {
    let alac = Format::ALAC.audio_format();
    let (fake, clock, ptp) = buffering(alac, alac);
    let start = clock.now();
    let (mut stream, _events) = connect(&fake.device(), &clock, &ptp);
    assert_eq!(stream.sound(), Sound::buffered(Format::ALAC));

    let (sessions, streams) = setups(&fake);
    let here = Value::String("127.0.0.1".into());
    assert_eq!(sessions[0]["timingProtocol"].as_string(), Some("PTP"));
    assert!(!sessions[0].contains_key("timingPort"));
    let info = sessions[0]["timingPeerInfo"].as_dictionary().unwrap();
    assert_eq!(info["Addresses"], Value::Array(vec![here.clone()]));
    assert_eq!(info["ID"], here);
    assert_eq!(
        sent(&fake, "SETPEERS"),
        [Value::Array(vec![here.clone(), here])]
    );
    assert!(sent(&fake, "SETPEERSX").is_empty());
    let setup = stream_of(&streams[0]);
    assert_eq!(setup["type"].as_unsigned_integer(), Some(103));
    assert!(!setup.contains_key("latencyMin"));
    assert!(fake.wait_for(|state| state.woken.first() == Some(&247)));

    let samples = tone(2);
    write_as_due(&mut stream, &clock, &samples);
    wait_for_named(&fake, 2);
    let first = latency(44_100);
    let state = fake.state();
    assert_eq!(
        state.packets.keys().copied().collect::<Vec<_>>(),
        [first, first + 352]
    );
    assert_eq!(state.samples(), samples);
    assert!(
        state
            .packets
            .values()
            .all(|packet| packet.format == Format::ALAC)
    );
    let seqs: Vec<u16> = state.packets.values().map(|packet| packet.seq).collect();
    assert_eq!(seqs[1], seqs[0].wrapping_add(1));
    drop(state);

    let anchors = sent(&fake, "SETRATEANCHORTIME");
    let anchor = &anchors[0];
    let played = NetworkTime::from_nanos(fake.master_time_at(start + Duration::from_millis(1_500)));
    assert_eq!(bits(anchor, "rate"), Some(1));
    assert_eq!(bits(anchor, "rtpTime"), Some(first.into()));
    assert_eq!(bits(anchor, "networkTimeSecs"), Some(played.seconds));
    assert_eq!(bits(anchor, "networkTimeFrac"), Some(played.fraction));
    assert_eq!(
        bits(anchor, "networkTimeTimelineID"),
        Some(crate::fake::MASTER)
    );
    stream.stop();
}

/// A speaker that takes ALAC at 48 kHz and 24-bit buffered gets it so,
/// each packet named so by its SSRC; one that lists PCM buffered, which
/// no SSRC names, gets PCM in realtime, and no peers are sent.
#[test]
fn each_buffered_packet_names_its_format_and_one_none_names_goes_in_realtime() {
    let deep = Format::from_name("ALAC/48000/24/2").unwrap();
    let (fake, clock, ptp) = buffering(deep.audio_format(), deep.audio_format());
    let (mut stream, _events) = connect(&fake.device(), &clock, &ptp);
    assert_eq!(stream.sound(), Sound::buffered(deep));
    let samples = tone(2);
    let start = clock.now();
    for (packet, samples) in samples.chunks(FRAMES_PER_PACKET * 2).enumerate() {
        let due = start + frames((packet * FRAMES_PER_PACKET) as u64, 48_000);
        clock.step(due.saturating_duration_since(clock.now()));
        stream.write(samples).unwrap();
    }
    wait_for_named(&fake, 2);
    let state = fake.state();
    assert!(state.packets.values().all(|packet| packet.format == deep));
    assert_eq!(state.samples(), samples);
    drop(state);
    stream.stop();

    let pcm = Format::PCM.audio_format();
    let (fake, clock, ptp) = buffering(pcm, pcm);
    let (stream, _events) = connect(&fake.device(), &clock, &ptp);
    assert_eq!(stream.sound(), Sound::realtime(Format::PCM));
    assert!(sent(&fake, "SETPEERS").is_empty());
    stream.stop();
}

/// A speaker that takes no more buffered sound isn't waited on once nobody
/// wants the stream: nor asked to end it, which it wouldn't answer.
#[test]
fn a_speaker_that_takes_no_more_sound_is_not_waited_on() {
    let alac = Format::ALAC.audio_format();
    let (fake, clock, ptp) = buffering(alac, alac);
    let (mut stream, mut events) = connect(&fake.device(), &clock, &ptp);
    let unwanted = Arc::new(AtomicBool::new(false));
    stream.set_cancel_flag(Arc::clone(&unwanted));
    let noise = noise(16, 16);
    stream
        .write(&noise[..FRAMES_PER_PACKET * CHANNELS])
        .unwrap();
    // Each packet from now on is due, and goes at once.
    clock.step(Duration::from_secs(3600));
    stream.write(&noise).unwrap();
    wait_for_named(&fake, 17);

    fake.state().sound_held = true;
    unwanted.store(true, Ordering::Relaxed);
    // They go as long as there's room for them on the way.
    let err = loop {
        if let Err(err) = stream.write(&noise) {
            break err;
        }
    };
    assert!(err.to_string().contains("takes no more sound"), "{err}");
    assert!(matches!(events.try_recv(), Ok(Event::Gone)));
    stream.stop();
    let ends = |request: &Received| request.method == "TEARDOWN";
    assert!(!fake.state().requests.iter().any(ends));
    fake.state().sound_held = false;
}

/// A connection there's no more room on, whose writes say so at once, as
/// a stream's do after a while; and its other end.
fn full() -> (TcpStream, TcpStream) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let mut data = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (other, _) = listener.accept().unwrap();
    data.set_nonblocking(true).unwrap();
    while data.write(&[0; 1 << 16]).is_ok() {}
    (data, other)
}

#[test]
fn a_write_that_waits_is_given_up_when_told_and_not_before() {
    let (mut data, _other) = full();
    let mut looks = 0;
    let up = || {
        looks += 1;
        looks == 3
    };
    // More than the system makes room for, however much that grows to.
    let more = vec![1; 32 << 20];
    let err = write_unless(&mut data, &more, up).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::TimedOut);
    assert_eq!(looks, 3);
}

/// What went before is not sent again.
#[test]
fn a_write_that_waits_goes_on_once_it_is_taken() {
    let (mut data, other) = full();
    let mut other = Some(other);
    let mut reading = None;
    let all: Vec<u8> = (0..3 << 20).map(|n| (n % 251) as u8 + 1).collect();
    let up = || {
        // It waited: read from now on.
        if let Some(mut other) = other.take() {
            reading = Some(std::thread::spawn(move || {
                let mut taken = Vec::new();
                other.read_to_end(&mut taken).map(|_| taken)
            }));
        }
        false
    };
    write_unless(&mut data, &all, up).unwrap();
    data.shutdown(Shutdown::Write).unwrap();
    let taken = reading.expect("it waited").join().unwrap().unwrap();
    let first = taken.iter().position(|&byte| byte != 0).unwrap();
    assert!(taken[first..] == all[..], "not as sent");
}

/// Flushed, buffered sound is held and dropped up to the next packet; what
/// comes after plays from a new time on the speaker's clock.
#[test]
fn a_buffered_flush_holds_drops_and_plays_from_a_new_time() {
    let alac = Format::ALAC.audio_format();
    let (fake, clock, ptp) = buffering(alac, alac);
    let (mut stream, _events) = connect(&fake.device(), &clock, &ptp);
    write_as_due(&mut stream, &clock, &tone(2));
    wait_for_named(&fake, 2);
    let last = *fake
        .state()
        .packets
        .values()
        .last()
        .map(|packet| &packet.seq)
        .unwrap();

    stream.flush().unwrap();
    let next = latency(44_100) + 2 * 352;
    let flushed = &sent(&fake, "FLUSHBUFFERED")[0];
    assert_eq!(
        bits(flushed, "flushUntilSeq").map(|seq| seq as u16),
        Some(last.wrapping_add(1))
    );
    assert!(bits(flushed, "flushUntilSeq").unwrap() >> 16 >= 103);
    assert_eq!(bits(flushed, "flushUntilTS"), Some(next.into()));
    let anchors = sent(&fake, "SETRATEANCHORTIME");
    assert_eq!(anchors.len(), 2);
    assert_eq!(bits(&anchors[1], "rate"), Some(0));

    let again = clock.now();
    write_as_due(&mut stream, &clock, &tone(1));
    wait_for_named(&fake, 3);
    let anchors = sent(&fake, "SETRATEANCHORTIME");
    let played = NetworkTime::from_nanos(fake.master_time_at(again + Duration::from_millis(1_500)));
    assert_eq!(bits(&anchors[2], "rate"), Some(1));
    assert_eq!(bits(&anchors[2], "rtpTime"), Some(next.into()));
    assert_eq!(bits(&anchors[2], "networkTimeSecs"), Some(played.seconds));
    assert_eq!(bits(&anchors[2], "networkTimeFrac"), Some(played.fraction));
    stream.stop();
}

/// A speaker whose PTP clock says nothing gets the format in realtime, on
/// a session timed by NTP, once the wait for its clock is past.
#[test]
fn a_speaker_whose_clock_is_silent_gets_sound_in_realtime() {
    let alac = Format::ALAC.audio_format();
    let (fake, clock, ptp) = buffering(alac, alac);
    fake.state().ptp_silent = true;
    let (stream, _events) = std::thread::scope(|scope| {
        scope.spawn(|| {
            assert!(fake.wait_for(|state| !state.peers.is_empty()));
            clock.step(MASTER_WAIT);
        });
        connect(&fake.device(), &clock, &ptp)
    });
    assert_eq!(stream.sound(), Sound::realtime(Format::ALAC));
    let (sessions, streams) = setups(&fake);
    let timing: Vec<_> = sessions
        .iter()
        .map(|session| session["timingProtocol"].as_string().unwrap())
        .collect();
    assert_eq!(timing, ["PTP", "NTP"]);
    assert_eq!(streams.len(), 1, "no buffered stream set up");
    assert_eq!(
        stream_of(&streams[0])["type"].as_unsigned_integer(),
        Some(0x60)
    );
    stream.stop();
}

/// A buffered stream turned down goes on to the next one down: here PCM in
/// realtime, as ALAC goes buffered alone.
#[test]
fn a_speaker_that_turns_a_buffered_stream_down_gets_the_next_one() {
    let (fake, clock, ptp) = buffering(Format::PCM.audio_format(), Format::ALAC.audio_format());
    fake.state().refuse_formats = vec![Format::ALAC];
    let (stream, _events) = connect(&fake.device(), &clock, &ptp);
    assert_eq!(stream.sound(), Sound::realtime(Format::PCM));
    let (_, streams) = setups(&fake);
    let types: Vec<_> = streams
        .iter()
        .map(|setup| stream_of(setup)["type"].as_unsigned_integer().unwrap())
        .collect();
    assert_eq!(types, [103, 0x60]);
    stream.stop();
}

/// Nothing goes buffered without PTP followed here, or to a speaker that
/// doesn't say it takes buffered sound timed by PTP.
#[test]
fn without_ptp_here_or_there_sound_goes_in_realtime() {
    let alac = Format::ALAC.audio_format();
    let (fake, clock, ptp) = buffering(alac, alac);
    let sender = Sender::new("Plays test");
    let (stream, _events) = AudioStream::connect_with_clock(
        &fake.device(),
        None,
        &sender,
        None,
        &|_| None,
        clock.clone(),
    )
    .unwrap();
    assert_eq!(stream.sound(), Sound::realtime(Format::ALAC));
    stream.stop();
    for bit in [Features::BUFFERED_AUDIO, Features::PTP] {
        let mut device = fake.device();
        device.features.0 &= !(1 << bit);
        let (stream, _events) = connect(&device, &clock, &ptp);
        assert_eq!(
            stream.sound(),
            Sound::realtime(Format::ALAC),
            "without bit {bit}"
        );
        stream.stop();
    }
    assert!(sent(&fake, "SETPEERS").is_empty());
}

/// A speaker that takes SETPEERSX (features bit 52) is told its peers in
/// it, each in a dictionary.
#[test]
fn a_speaker_that_takes_setpeersx_is_told_its_peers_in_it() {
    let alac = Format::ALAC.audio_format();
    let (fake, clock, ptp) = buffering(alac, alac);
    let mut device = fake.device();
    device.features.0 |= 1 << Features::PEERS_EXTENDED;
    let (stream, _events) = connect(&device, &clock, &ptp);
    assert_eq!(stream.sound(), Sound::buffered(Format::ALAC));
    assert!(sent(&fake, "SETPEERS").is_empty());
    let peers = sent(&fake, "SETPEERSX");
    let peer = &peers[0].as_array().unwrap()[0];
    let here = Value::String("127.0.0.1".into());
    assert_eq!(peer.as_dictionary().unwrap()["ID"], here);
    assert_eq!(
        fake.state().peers,
        ["127.0.0.1".parse::<IpAddr>().unwrap(); 2]
    );
    stream.stop();
}

/// A stream to a fake of `kind`, told `device` is it, on a clock stepped
/// from now.
fn speaking_to(kind: Kind, device: impl FnOnce(&mut Device)) -> (FakeReceiver, AudioStream, Clock) {
    let clock = Clock::stepped(Instant::now());
    let fake = FakeReceiver::start_with_clock(kind, clock.clone());
    let mut found = fake.device();
    device(&mut found);
    let (stream, _events) = AudioStream::connect_with_clock(
        &found,
        None,
        &Sender::new("Plays test"),
        None,
        &|_| None,
        clock.clone(),
    )
    .unwrap();
    (fake, stream, clock)
}

/// What `fake` was asked or told of its volume.
fn volume_requests(fake: &FakeReceiver) -> usize {
    let state = fake.state();
    (state.requests.iter())
        .filter(|request| request.body.starts_with(b"volume"))
        .count()
}

/// What `fake` hears of `sent`, a packet, written to `stream` once it's
/// past due.
fn heard_of(
    fake: &FakeReceiver,
    stream: &mut AudioStream,
    clock: &Clock,
    sent: &[f32],
) -> Vec<f32> {
    clock.step(frames(2 * FRAMES_PER_PACKET as u64, 44_100));
    fake.state().packets.clear();
    stream.write(sent).unwrap();
    assert!(fake.wait_for(|state| state.packets.len() == 1));
    fake.state().samples()
}

/// Whether `heard` is `sent` scaled by `gain`, to a 16-bit sample.
fn scaled(heard: &[f32], sent: &[f32], gain: f32) -> bool {
    let near = |(heard, sent): (&f32, &f32)| (heard - sent * gain).abs() <= 1.0 / 32_768.0;
    heard.len() == sent.len() && heard.iter().zip(sent).all(near)
}

/// A speaker that leaves its volume to us is told none, and not asked: its
/// samples are scaled to it, as loud as one that does it itself plays, from
/// the next written on, whether we set it or someone did on the speaker.
/// It starts at full, and muted, it's sent silence.
#[test]
fn a_speaker_that_leaves_its_volume_to_us_gets_its_sound_scaled() {
    let (fake, mut stream, clock) =
        speaking_to(Kind::OldSpeaker, |device| device.leaves.volume = true);
    let sent = tone(1);
    let write = |stream: &mut AudioStream| heard_of(&fake, stream, &clock, &sent);
    assert_eq!(stream.volume().unwrap(), 1.0);
    assert!(scaled(&write(&mut stream), &sent, 1.0));
    stream.set_volume(1.0 / 3.0, false).unwrap();
    assert!(scaled(&write(&mut stream), &sent, 0.1), "20 dB down");
    assert!((stream.volume().unwrap() - 1.0 / 3.0).abs() < 1e-6);
    stream.set_volume(1.0 / 3.0, true).unwrap();
    assert!(scaled(&write(&mut stream), &sent, 0.0));
    assert!(stream.note_speaker_volume(1.0 / 3.0));
    assert!(scaled(&write(&mut stream), &sent, 0.1));
    assert!(stream.note_speaker_volume(0.0));
    assert!(scaled(&write(&mut stream), &sent, 0.0));
    assert!(stream.note_speaker_volume(7.0));
    assert_eq!(stream.volume().unwrap(), 1.0);
    assert!(
        scaled(&write(&mut stream), &sent, 1.0),
        "no louder than full"
    );
    assert_eq!(volume_requests(&fake), 0);
}

/// A speaker that leaves only muting to us does its volume itself: muted,
/// here or on the speaker, it's sent silence, and never told to be silent.
#[test]
fn a_speaker_that_leaves_muting_to_us_is_sent_silence() {
    let (fake, mut stream, clock) =
        speaking_to(Kind::OldSpeaker, |device| device.leaves.mute = true);
    let sent = tone(1);
    let write = |stream: &mut AudioStream| heard_of(&fake, stream, &clock, &sent);
    stream.set_volume(0.5, false).unwrap();
    assert_eq!(fake.state().volume_db, -15.0);
    assert!(scaled(&write(&mut stream), &sent, 1.0));
    stream.set_volume(0.5, true).unwrap();
    assert_eq!(fake.state().volume_db, -30.0);
    assert!(scaled(&write(&mut stream), &sent, 0.0));
    assert!(stream.note_speaker_volume(0.2));
    assert!(scaled(&write(&mut stream), &sent, 1.0));
    assert!(stream.note_speaker_volume(0.0));
    assert!(scaled(&write(&mut stream), &sent, 0.0));
}

/// A speaker that does its volume itself plays what it's sent as it is,
/// however it's set, so it's never turned down twice.
#[test]
fn a_speaker_that_does_its_volume_itself_gets_its_sound_as_it_is() {
    let (fake, mut stream, clock) = speaking_to(Kind::OldSpeaker, |_| {});
    let sent = tone(1);
    stream.set_volume(0.5, false).unwrap();
    assert!(!stream.note_speaker_volume(0.2));
    let heard = heard_of(&fake, &mut stream, &clock, &sent);
    assert!(scaled(&heard, &sent, 1.0));
    assert_eq!(fake.state().volume_db, -15.0);
}

/// Noise of samples of `bits` bits, which no codec makes shorter: as loud
/// as can be with 16.
fn noise(packets: usize, bits: u32) -> Vec<f32> {
    let mut last = 1u32;
    (0..packets * FRAMES_PER_PACKET * CHANNELS)
        .map(|_| {
            last = last.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            f32::from((last >> 16) as u16 as i16 >> (16 - bits)) / 32_768.0
        })
        .collect()
}

/// The packets that came to `fake`, in order, each with its RTP time.
fn came(fake: &FakeReceiver) -> Vec<(u32, Packet)> {
    let state = fake.state();
    (state.packets.iter())
        .map(|(timestamp, packet)| (*timestamp, packet.clone()))
        .collect()
}

/// How many earlier frames came in each of `packets`, checked to be those
/// of the packets right before it.
fn carried(packets: &[(u32, Packet)]) -> Vec<usize> {
    let count = |(at, (_, packet)): (usize, &(u32, Packet))| {
        for (back, (time, frame)) in packet.earlier.iter().enumerate() {
            let (sent_at, sent) = &packets[at - 1 - back];
            assert_eq!((time, frame), (sent_at, &sent.frame), "{back} before {at}");
        }
        packet.earlier.len()
    };
    packets.iter().enumerate().map(count).collect()
}

/// A HomePod, which lists RFC 2198's packets, gets the frames of up to
/// seven packets before in each, as they fit: none from before a flush. It
/// has them of one that's sent again as well.
#[test]
fn a_homepod_gets_the_frames_before_in_each_packet() {
    let (fake, mut stream, clock) = speaking_to(Kind::HomePod, |_| {});
    write_as_due(&mut stream, &clock, &tone(10));
    assert!(fake.wait_for(|state| state.packets.len() == 10));
    let packets = came(&fake);
    assert_eq!(carried(&packets), [0, 1, 2, 3, 4, 5, 6, 7, 7, 7]);
    assert_eq!(stream.earlier.len(), rtp::EARLIER, "no more are kept");
    let heard: Vec<f32> = (packets.iter())
        .flat_map(|(_, packet)| packet.samples.clone())
        .collect();
    assert_eq!(heard, tone(10));
    let second = packets[1].1.seq;
    fake.ask_again(second, 2);
    stream.wait_till_asked();

    stream.flush().unwrap();
    write_as_due(&mut stream, &clock, &tone(2));
    let again = [second, second.wrapping_add(1)];
    assert!(fake.wait_for(|state| state.resent == again));
    assert!(fake.wait_for(|state| state.packets.len() == 12));
    assert_eq!(carried(&came(&fake))[10..], [0, 1]);
    assert!(fake.state().repeated.is_empty(), "each came once");
    stream.stop();
}

/// Sound that fills a packet is sent with none beside it, and what fits
/// goes again once there's room: no packet is longer than the network's.
#[test]
fn a_packet_carries_no_more_than_the_network_takes() {
    let (fake, mut stream, clock) = speaking_to(Kind::HomePod, |_| {});
    let sound = [noise(2, 16), tone(3), noise(3, 10), noise(3, 4)].concat();
    write_as_due(&mut stream, &clock, &sound);
    assert!(fake.wait_for(|state| state.packets.len() == 11));
    let packets = came(&fake);
    // Noise is too long to go again: none past it either. Quieter, one
    // fills more than half a packet, then less.
    let lengths: Vec<usize> = (packets.iter())
        .map(|(_, packet)| packet.frame.len())
        .collect();
    assert_eq!(
        carried(&packets),
        [0, 0, 0, 1, 2, 3, 0, 0, 0, 1, 1],
        "frames of {lengths:?} bytes"
    );
    for (_, packet) in &packets {
        let beside: usize = packet
            .earlier
            .iter()
            .map(|(_, frame)| 4 + frame.len())
            .sum();
        // IPv6's headers and UDP's, its own, the last header, and the seal.
        let long = 40 + 8 + 12 + beside + 1 + packet.frame.len() + 16 + 8;
        assert!(beside == 0 || long <= 1_500, "{long}");
    }
    let heard: Vec<f32> = (packets.iter())
        .flat_map(|(_, packet)| packet.samples.clone())
        .collect();
    assert_eq!(heard, sound);
    stream.stop();
}

/// A speaker that lists only AirPlay 1's way gets each packet again, whole,
/// right before the next, but none from before a flush; one that lists none
/// gets each once.
#[test]
fn a_speaker_gets_each_packet_again_before_the_next_if_it_lists_that() {
    let lists = |device: &mut Device| device.features.0 |= 1 << Features::AUDIO_REDUNDANT;
    let lists_not = |device: &mut Device| device.features.0 &= !(1 << Features::AUDIO_REDUNDANT);
    for kind in [Kind::Speaker, Kind::OldSpeaker, Kind::EncryptedSpeaker] {
        let (fake, mut stream, clock) = speaking_to(kind, lists);
        write_as_due(&mut stream, &clock, &tone(3));
        stream.flush().unwrap();
        write_as_due(&mut stream, &clock, &tone(2));
        assert!(fake.wait_for(|state| state.packets.len() == 5));
        let packets = came(&fake);
        let seqs: Vec<u16> = packets.iter().map(|(_, packet)| packet.seq).collect();
        assert_eq!(
            fake.state().repeated,
            [seqs[0], seqs[1], seqs[3]],
            "{kind:?}"
        );
        assert_eq!(carried(&packets), [0; 5], "{kind:?}");
        stream.stop();

        let (fake, mut stream, clock) = speaking_to(kind, lists_not);
        write_as_due(&mut stream, &clock, &tone(3));
        assert!(fake.wait_for(|state| state.packets.len() == 3));
        assert!(fake.state().repeated.is_empty(), "{kind:?}");
        assert_eq!(carried(&came(&fake)), [0; 3], "{kind:?}");
        stream.stop();
    }
}

/// Buffered sound, of which nothing is lost, goes once.
#[test]
fn buffered_sound_goes_once() {
    let alac = Format::ALAC.audio_format();
    for bit in [Features::AUDIO_REDUNDANT, Features::RFC2198_REDUNDANT] {
        let (fake, clock, ptp) = buffering(alac, alac);
        let mut device = fake.device();
        device.features.0 &= !(1 << Features::AUDIO_REDUNDANT);
        device.features.0 |= 1 << bit;
        let (mut stream, _events) = connect(&device, &clock, &ptp);
        assert!(stream.sound().buffered);
        write_as_due(&mut stream, &clock, &tone(3));
        wait_for_named(&fake, 3);
        assert_eq!(carried(&came(&fake)), [0; 3]);
        assert!(fake.state().repeated.is_empty());
        stream.stop();
    }
}

fn cover() -> Artwork {
    Artwork::of(Arc::from(&b"\xff\xd8\xff\xe0a JPEG"[..])).unwrap()
}

/// A song of 100 seconds, `position` seconds in at `at`, playing.
fn song(title: &str, artwork: Option<Artwork>, position: f64, at: Instant) -> NowPlaying {
    NowPlaying {
        title: title.into(),
        artist: Some("Artist".into()),
        album: Some("Album".into()),
        artwork,
        playing: true,
        progress: Some(now_playing::Progress {
            position,
            at,
            speed: 1.0,
            duration: 100.0,
        }),
    }
}

/// What the fake was told plays since it was last asked.
fn told(fake: &FakeReceiver) -> Vec<Shown> {
    std::mem::take(&mut fake.state().shown)
}

/// An AirPlay 1 speaker is told the title, artist and album, the cover
/// and the progress, each from the RTP time heard now: past the first
/// frame by the second heard since the speaker's latency.
#[test]
fn a_speaker_is_told_what_plays_from_the_rtp_time_heard_now() {
    let (fake, mut stream, clock) = speaking_to(Kind::OldSpeaker, |_| {});
    let start = clock.now();
    write_as_due(&mut stream, &clock, &silence(300));
    clock.step(start + stream.latency() + Duration::from_secs(1) - clock.now());
    let heard = 66_150 + 44_100;
    stream
        .show(Some(&song("Song", Some(cover()), 1.0, clock.now())))
        .unwrap();
    let told = told(&fake);
    assert_eq!(told.len(), 3, "{told:?}");
    let Shown::Listing { items, rtptime } = &told[0] else {
        panic!("{told:?}");
    };
    assert_eq!(*rtptime, Some(heard));
    assert_eq!(items.len(), 3);
    assert_eq!(told[0].item(b"minm"), Some("Song"));
    assert_eq!(told[0].item(b"asar"), Some("Artist"));
    assert_eq!(told[0].item(b"asal"), Some("Album"));
    let artwork = Shown::Artwork {
        kind: "image/jpeg".into(),
        bytes: cover().bytes.to_vec(),
        rtptime: Some(heard),
    };
    assert_eq!(told[1], artwork);
    // A second in: it started a second before what's heard now.
    let progress = Shown::Progress {
        start: heard - 44_100,
        current: heard,
        end: heard - 44_100 + 100 * 44_100,
    };
    assert_eq!(told[2], progress);
    stream.stop();
}

/// Before anything is heard, what plays holds from the first frame, and
/// is where it will be once that's heard.
#[test]
fn a_speaker_told_what_plays_before_it_hears_anything_has_it_from_the_first_frame() {
    let (fake, mut stream, clock) = speaking_to(Kind::OldSpeaker, |_| {});
    let latency = stream.latency().as_secs_f64();
    stream
        .show(Some(&song("Song", None, 1.0, clock.now())))
        .unwrap();
    let told = told(&fake);
    assert_eq!(told.len(), 2, "no cover to tell: {told:?}");
    let first = 66_150;
    let Shown::Progress { start, current, .. } = told[1] else {
        panic!("{told:?}");
    };
    assert_eq!(current, first);
    // Two and a half seconds in once heard: before RTP time 0.
    let ahead = ((1.0 + latency) * 44_100.0).round() as u32;
    assert_eq!(start, first.wrapping_sub(ahead));
    stream.stop();
}

/// What's told once isn't told again as it plays on; a seek is, alone; a
/// new song with the album's cover is told without the cover.
#[test]
fn a_speaker_is_told_only_what_changed() {
    let (fake, mut stream, clock) = speaking_to(Kind::OldSpeaker, |_| {});
    let artwork = cover();
    let at = clock.now();
    stream
        .show(Some(&song("Song", Some(artwork.clone()), 1.0, at)))
        .unwrap();
    assert_eq!(told(&fake).len(), 3);
    clock.step(Duration::from_secs(3));
    let later = clock.now();
    stream
        .show(Some(&song("Song", Some(artwork.clone()), 4.1, later)))
        .unwrap();
    assert_eq!(told(&fake), []);
    // Paused, or sought.
    let mut paused = song("Song", Some(artwork.clone()), 4.0, later);
    paused.playing = false;
    paused.progress.as_mut().unwrap().speed = 0.0;
    stream.show(Some(&paused)).unwrap();
    stream
        .show(Some(&song("Song", Some(artwork.clone()), 40.0, later)))
        .unwrap();
    let told_now = told(&fake);
    assert_eq!(told_now.len(), 2, "{told_now:?}");
    assert!(
        told_now
            .iter()
            .all(|shown| matches!(shown, Shown::Progress { .. }))
    );
    // The next song, with the album's cover.
    stream
        .show(Some(&song("Next", Some(artwork), 0.0, later)))
        .unwrap();
    let told_now = told(&fake);
    assert_eq!(told_now.len(), 2, "{told_now:?}");
    assert_eq!(told_now[0].item(b"minm"), Some("Next"));
    assert!(matches!(told_now[1], Shown::Progress { .. }));
    // Nothing plays: what it shows stays, as nothing tells it otherwise.
    stream.show(None).unwrap();
    assert_eq!(told(&fake), []);
    stream.stop();
}

/// A speaker is told only what it lists it shows; one that lists none of
/// it, as the first AirPort Express, nothing.
#[test]
fn a_speaker_is_told_only_what_it_lists() {
    let (fake, mut stream, clock) =
        speaking_to(Kind::OldSpeaker, |device| device.metadata = vec![2]);
    stream
        .show(Some(&song("Song", Some(cover()), 1.0, clock.now())))
        .unwrap();
    let told_now = told(&fake);
    assert_eq!(told_now.len(), 1);
    assert!(matches!(told_now[0], Shown::Progress { .. }));
    stream.stop();

    let (fake, mut stream, clock) = speaking_to(Kind::EncryptedSpeaker, |_| {});
    stream
        .show(Some(&song("Song", Some(cover()), 1.0, clock.now())))
        .unwrap();
    assert_eq!(told(&fake), []);
    let set = |request: &&Received| request.method == "SET_PARAMETER";
    assert!(
        fake.state()
            .requests
            .iter()
            .filter(set)
            .all(|request| { String::from_utf8_lossy(&request.body).starts_with("volume:") })
    );
    stream.stop();
}

/// A kind of what plays that the speaker turns down, as some answer 500
/// to a DMAP listing, isn't sent again; the stream and the rest go on.
#[test]
fn what_a_speaker_turns_down_is_not_sent_again() {
    let (fake, mut stream, clock) = speaking_to(Kind::OldSpeaker, |_| {});
    fake.state().refuse_shown = vec!["application/x-dmap-tagged"];
    let at = clock.now();
    stream
        .show(Some(&song("Song", Some(cover()), 1.0, at)))
        .unwrap();
    stream
        .show(Some(&song("Next", Some(cover()), 0.0, at)))
        .unwrap();
    let listings = fake
        .state()
        .requests
        .iter()
        .filter(|request| request.header("Content-Type") == Some("application/x-dmap-tagged"))
        .count();
    assert_eq!(listings, 1);
    let told_now = told(&fake);
    assert!(
        told_now
            .iter()
            .all(|shown| !matches!(shown, Shown::Listing { .. }))
    );
    assert_eq!(
        told_now.len(),
        4,
        "a cover and progress for each: {told_now:?}"
    );
    stream.write(&silence(1)).unwrap();
    assert!(fake.wait_for(|state| !state.packets.is_empty()));
    stream.stop();
}

/// A speaker that takes MediaRemote's now playing (features bit 50), as
/// a HomePod, is told by it alone: each song whole, cover and all, then
/// where it is, and whether it plays; and once nothing plays, nothing,
/// stopped.
#[test]
fn a_homepod_is_told_what_plays_as_media_remote_does() {
    let (fake, mut stream, clock) = speaking_to(Kind::HomePod, |_| {});
    let artwork = cover();
    let at = clock.now();
    stream
        .show(Some(&song("Song", Some(artwork.clone()), 1.0, at)))
        .unwrap();
    let mut told_now = told(&fake);
    // First, once, the commands it may ask for, seeking by its time bar too.
    let commands = offered(&told_now.remove(0));
    let numbers: Vec<u64> = commands.iter().map(|(number, _)| *number).collect();
    assert_eq!(numbers, [0, 1, 2, 4, 5, 24]);
    assert_eq!(commands.iter().filter(|(_, scrubbed)| *scrubbed).count(), 1);
    assert_eq!(commands[5], (24, true));
    assert_eq!(told_now.len(), 2, "{told_now:?}");
    let (_, replace) = told_now[0].now_playing_info().unwrap();
    assert!(replace);
    let text = |shown: &Shown, name| {
        shown
            .info(name)
            .and_then(Value::as_string)
            .map(str::to_owned)
    };
    let real = |shown: &Shown, name| shown.info(name).and_then(Value::as_real);
    assert_eq!(text(&told_now[0], "Title").as_deref(), Some("Song"));
    assert_eq!(text(&told_now[0], "Artist").as_deref(), Some("Artist"));
    assert_eq!(text(&told_now[0], "Album").as_deref(), Some("Album"));
    assert_eq!(real(&told_now[0], "Duration"), Some(100.0));
    assert_eq!(real(&told_now[0], "ElapsedTime"), Some(1.0));
    assert_eq!(real(&told_now[0], "PlaybackRate"), Some(1.0));
    let data = told_now[0].info("ArtworkData").and_then(Value::as_data);
    assert_eq!(data, Some(&artwork.bytes[..]));
    let item = text(&told_now[0], "ContentItemIdentifier").unwrap();
    assert_eq!(told_now[1].playback_state(), Some(now_playing::PLAYING));
    let dmap =
        |request: &&Received| request.header("Content-Type") == Some("application/x-dmap-tagged");
    assert_eq!(fake.state().requests.iter().filter(dmap).count(), 0);

    // Paused, two seconds on: where it is, the same item, and paused.
    clock.step(Duration::from_secs(2));
    let mut paused = song("Song", Some(artwork.clone()), 3.0, clock.now());
    paused.playing = false;
    paused.progress.as_mut().unwrap().speed = 0.0;
    stream.show(Some(&paused)).unwrap();
    let told_now = told(&fake);
    assert_eq!(told_now.len(), 2, "{told_now:?}");
    let (update, replace) = told_now[0].now_playing_info().unwrap();
    assert!(!replace);
    assert!(!update.contains_key(&now_playing::key("ArtworkData")));
    assert_eq!(
        text(&told_now[0], "ContentItemIdentifier"),
        Some(item.clone())
    );
    assert_eq!(real(&told_now[0], "ElapsedTime"), Some(3.0));
    assert_eq!(real(&told_now[0], "PlaybackRate"), Some(0.0));
    assert_eq!(told_now[1].playback_state(), Some(now_playing::PAUSED));

    // The next song is a new item.
    stream
        .show(Some(&song("Next", Some(artwork), 0.0, clock.now())))
        .unwrap();
    let told_now = told(&fake);
    assert_eq!(told_now.len(), 2, "{told_now:?}");
    assert!(told_now[0].now_playing_info().unwrap().1);
    assert_ne!(text(&told_now[0], "ContentItemIdentifier"), Some(item));

    // Nothing plays.
    stream.show(None).unwrap();
    let told_now = told(&fake);
    assert_eq!(told_now.len(), 2, "{told_now:?}");
    let (info, replace) = told_now[0].now_playing_info().unwrap();
    assert!(replace && info.is_empty());
    assert_eq!(told_now[1].playback_state(), Some(now_playing::STOPPED));
    stream.show(None).unwrap();
    assert_eq!(told(&fake), []);
    stream.stop();
}

/// The commands a speaker told as MediaRemote does was told it may ask
/// for: each by its number, and whether a time bar's drag asks for it.
fn offered(shown: &Shown) -> Vec<(u64, bool)> {
    let Shown::MediaRemote(message) = shown else {
        panic!("{shown:?}");
    };
    let kind = message.get("type").and_then(Value::as_string);
    assert_eq!(kind, Some("updateMRSupportedCommands"));
    let params = message.get("params").and_then(Value::as_dictionary);
    let commands = params
        .and_then(|params| params.get("mrSupportedCommandsFromSender"))
        .and_then(Value::as_array)
        .expect("the commands");
    commands
        .iter()
        .map(|command| {
            let info: Dictionary = plist::from_bytes(command.as_data().unwrap()).unwrap();
            assert_eq!(
                info.get("kCommandInfoEnabledKey"),
                Some(&Value::Boolean(true))
            );
            let number = info.get("kCommandInfoCommandKey");
            let options = info
                .get("kCommandInfoOptionsKey")
                .and_then(Value::as_dictionary);
            let scrubbed = options
                .and_then(|options| {
                    options.get("kMRMediaRemoteCommandInfoCanBeControlledByScrubbingKey")
                })
                .and_then(Value::as_boolean);
            (
                number.and_then(Value::as_unsigned_integer).unwrap(),
                scrubbed == Some(true),
            )
        })
        .collect()
}

/// A speaker that turns MediaRemote down is told what it lists by
/// SET_PARAMETER from then on.
#[test]
fn a_speaker_that_turns_media_remote_down_is_told_by_set_parameter() {
    let (fake, mut stream, clock) = speaking_to(Kind::HomePod, |_| {});
    fake.state().refuse_shown = vec!["application/x-apple-binary-plist"];
    let at = clock.now();
    stream
        .show(Some(&song("Song", Some(cover()), 1.0, at)))
        .unwrap();
    let told_now = told(&fake);
    assert_eq!(told_now.len(), 3, "{told_now:?}");
    assert_eq!(told_now[0].item(b"minm"), Some("Song"));
    fake.state().refuse_shown.clear();
    stream
        .show(Some(&song("Next", Some(cover()), 0.0, at)))
        .unwrap();
    let told_now = told(&fake);
    assert!(
        told_now
            .iter()
            .all(|shown| !matches!(shown, Shown::MediaRemote(_)))
    );
    stream.stop();
}
