use super::*;
use crate::fake::{FakeReceiver, Kind};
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

/// A writer held up past when packets were due sends them at once,
/// waiting for none: it catches up rather than holding the sound back.
/// Written on the test's thread, any wait would be for good.
#[test]
fn a_writer_behind_its_time_sends_what_is_past_due_at_once() {
    let start = Instant::now();
    let clock = Clock::stepped(start);
    let fake = FakeReceiver::start_by(Kind::Speaker, clock.clone());
    let (mut stream, _events) = AudioStream::connect_by(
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
fn me() -> ptp::ClockId {
    ptp::clock_id("02:00:00:00:00:99").unwrap()
}

/// A speaker that lists `realtime` and `buffered` formats, its PTP clock
/// said to a follower here; and the clock both go by, from now.
fn buffering(realtime: u64, buffered: u64) -> (FakeReceiver, Clock, Arc<Ptp>) {
    let clock = Clock::stepped(Instant::now());
    let fake = FakeReceiver::start_by(Kind::Speaker, clock.clone());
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
    let deep = Format::named("ALAC/48000/24/2").unwrap();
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
    let (stream, _events) = AudioStream::connect_by(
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
