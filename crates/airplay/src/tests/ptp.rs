use std::net::{Ipv4Addr, UdpSocket};

use super::*;

const MASTER: ClockId = 0x0200_00FF_FE00_0002;
const ME: ClockId = 0x0200_00FF_FE00_0099;
const SECOND: i128 = 1_000_000_000;

#[test]
fn a_senders_clock_id_is_its_mac_with_ff_fe_between_its_halves() {
    assert_eq!(clock_id("02:00:00:00:00:02"), Some(MASTER));
    assert_eq!(clock_id("A4:83:E7:12:34:56"), Some(0xA483_E7FF_FE12_3456));
    for bad in [
        "",
        "02:00:00:00:00",
        "02:00:00:00:00:02:03",
        "02:00:00:00:00:GG",
    ] {
        assert_eq!(clock_id(bad), None, "{bad:?}");
    }
}

/// No port is opened for a sender whose id gives no clock id.
#[test]
fn a_sender_whose_id_is_no_mac_gets_no_follower() {
    let sender = Sender {
        id: "not a MAC".into(),
        ..Sender::new("Plays")
    };
    let refused = Ptp::start(&sender).map(|_| ());
    assert!(
        matches!(&refused, Err(Error::Protocol(why)) if why.contains("not a MAC")),
        "{refused:?}"
    );
}

#[test]
fn a_follow_up_gives_when_its_sync_left_corrected() {
    let sent = 1_700_000_000 * SECOND as u128 + 123_456_789;
    let mut message = follow_up(MASTER, sent, 7);
    assert_eq!(follow_up_time(&message), Some(sent as i128));
    let header = Header::parse(&message).unwrap();
    assert_eq!((header.kind, header.source), (FOLLOW_UP, MASTER));
    // A correction of 1.5 ns, in 2^-16ths, and one back by 2 ns.
    message[8..16].copy_from_slice(&(3i64 << 15).to_be_bytes());
    assert_eq!(follow_up_time(&message), Some(sent as i128 + 1));
    message[8..16].copy_from_slice(&(-2i64 << 16).to_be_bytes());
    assert_eq!(follow_up_time(&message), Some(sent as i128 - 2));
}

#[test]
fn what_is_short_or_of_another_kind_is_no_follow_up_or_announce() {
    let message = follow_up(MASTER, 5, 1);
    assert_eq!(follow_up_time(&message[..FOLLOW_UP_LENGTH - 1]), None);
    assert_eq!(announced(&message), None);
    let mut sync = message;
    sync[0] = 0x10;
    assert_eq!(follow_up_time(&sync), None);
    let announce = announce(MASTER, 128, 1);
    assert_eq!(follow_up_time(&announce), None);
    assert_eq!(announced(&announce[..ANNOUNCE_LENGTH - 1]), None);
    assert_eq!(Header::parse(&[0; HEADER - 1]), None);
}

/// An Announce as nqptp sends one: transportSpecific 1, version 2, from
/// and of its own clock.
#[test]
fn an_announce_names_its_clock_as_the_grandmaster_at_its_priority() {
    let message = announce(ME, 247, 9);
    assert_eq!(message[0], 0x1B);
    assert_eq!(message[1], 0x02);
    assert_eq!(u16::from_be_bytes([message[2], message[3]]), 64);
    assert_eq!(announced(&message), Some((247, ME)));
    assert_eq!(Header::parse(&message).unwrap().source, ME);
    assert_eq!(u16::from_be_bytes([message[30], message[31]]), 9);
}

#[test]
fn the_first_sample_is_taken_as_it_is() {
    let at = Instant::now();
    assert_eq!(smoothed(None, 42, at), (42, at));
}

/// In a master's first second, a sample that came quicker is taken at
/// once, and one that came slower is left out.
#[test]
fn in_a_masters_first_second_only_quicker_samples_count() {
    let since = Instant::now();
    let at = since + Duration::from_millis(999);
    assert_eq!(smoothed(Some((1_000, since)), 1_500, at), (1_500, since));
    assert_eq!(smoothed(Some((1_000, since)), 500, at), (1_000, since));
}

/// After it, one quicker moves the time on by a 16th of it, and one
/// slower puts it back by a 256th of it, of 2.5 ms at most.
#[test]
fn after_a_masters_first_second_samples_move_the_time_a_little() {
    let since = Instant::now();
    let at = since + Duration::from_secs(1);
    let before = Some((1_000_000, since));
    assert_eq!(smoothed(before, 1_160_000, at).0, 1_010_000);
    assert_eq!(smoothed(before, 1_000_000 - 25_600, at).0, 1_000_000 - 100);
    let far_back = smoothed(before, 1_000_000 - 10 * MAX_PULLED_BACK, at).0;
    assert_eq!(far_back, 1_000_000 - MAX_PULLED_BACK / 256);
}

/// A master on this computer: where it listens, and what it heard.
struct Master {
    socket: UdpSocket,
}

impl Master {
    fn new() -> Self {
        Self {
            socket: UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap(),
        }
    }

    fn port(&self) -> u16 {
        self.socket.local_addr().unwrap().port()
    }

    fn send(&self, to: SocketAddr, message: &[u8]) {
        self.socket.send_to(message, to).unwrap();
    }

    /// The next Announce it hears: its priority and grandmaster.
    fn heard(&self) -> (u8, ClockId) {
        let mut buffer = [0; 128];
        let (n, _) = self.socket.recv_from(&mut buffer).unwrap();
        announced(&buffer[..n]).expect("an Announce")
    }
}

fn here() -> IpAddr {
    Ipv4Addr::LOCALHOST.into()
}

/// A follower on any free ports here, its Announces going to `master`.
fn follower(clock: &Clock, master: &Master) -> Arc<Ptp> {
    let ptp = Ptp::listen(clock.clone(), ME, here(), (0, 0), master.port()).unwrap();
    Arc::new(ptp)
}

/// A master heard, at 1,000 s on its clock, is followed: its id, and its
/// time as ours goes on. It's woken at its first Announce: one a step
/// better than it at once, one a step worse 150 ms on.
#[test]
fn a_speakers_master_is_followed_from_its_follow_up() {
    let start = Instant::now();
    let clock = Clock::stepped(start);
    let master = Master::new();
    let ptp = follower(&clock, &master);
    let following = ptp.follow(here());
    let (_, general) = ptp.addresses();

    master.send(general, &announce(MASTER, 248, 1));
    assert_eq!(master.heard(), (247, ME));
    let time = 1_000 * SECOND as u128;
    master.send(general, &follow_up(MASTER, time, 1));
    let heard = following
        .master_within(start, Duration::from_secs(5))
        .unwrap();
    assert_eq!(heard.id, MASTER);

    let later = start + Duration::from_millis(1_500);
    let (id, at) = following.time_at(later).unwrap();
    assert_eq!(id, MASTER);
    assert_eq!(at, NetworkTime::from_nanos(time + 1_500_000_000));
    assert_eq!(at.seconds, 1_001);
    assert_eq!(at.fraction, 1 << 63);

    clock.step(SECOND_ANNOUNCE);
    assert_eq!(master.heard(), (249, ME));
}

/// Nothing comes of a master but from a speaker's PTP port, once it has
/// announced itself; without that, the wait for it ends on the clock.
#[test]
fn a_master_from_another_port_or_not_announced_is_not_heard() {
    let start = Instant::now();
    let clock = Clock::stepped(start);
    let master = Master::new();
    let ptp = follower(&clock, &master);
    let following = ptp.follow(here());
    let (_, general) = ptp.addresses();

    let elsewhere = Master::new();
    elsewhere.send(general, &announce(MASTER, 248, 1));
    elsewhere.send(general, &follow_up(MASTER, 5, 1));
    master.send(general, &follow_up(MASTER, 5, 2));
    // Heard after those, as they came first.
    master.send(general, &announce(MASTER, 248, 3));
    assert_eq!(master.heard(), (247, ME));
    assert_eq!(following.time_at(start), None);

    // Past the wait, which is from when it started.
    clock.step(Duration::from_secs(5));
    assert_eq!(following.master_within(start, Duration::from_secs(5)), None);
}

/// A speaker that follows another master is followed there afresh: woken,
/// and its time from the new one's Follow_Up alone.
#[test]
fn a_speaker_that_changes_master_is_followed_afresh() {
    let start = Instant::now();
    let clock = Clock::stepped(start);
    let master = Master::new();
    let ptp = follower(&clock, &master);
    let following = ptp.follow(here());
    let (_, general) = ptp.addresses();

    master.send(general, &announce(MASTER, 248, 1));
    assert_eq!(master.heard(), (247, ME));
    master.send(general, &follow_up(MASTER, 1_000 * SECOND as u128, 1));
    following
        .master_within(start, Duration::from_secs(5))
        .unwrap();

    let other = MASTER + 1;
    master.send(general, &announce(other, 200, 2));
    assert_eq!(master.heard(), (199, ME));
    assert_eq!(following.time_at(start), None, "the old master's time");
    let time = 10 * SECOND as u128;
    master.send(general, &follow_up(other, time, 2));
    let heard = following
        .master_within(start, Duration::from_secs(5))
        .unwrap();
    assert_eq!(heard.id, other);
    assert_eq!(
        following.time_at(start),
        Some((other, NetworkTime::from_nanos(time)))
    );
}

/// A speaker is followed while any stream follows it.
#[test]
fn a_speaker_is_let_go_of_once_no_stream_follows_it() {
    let clock = Clock::stepped(Instant::now());
    let master = Master::new();
    let ptp = follower(&clock, &master);
    let (first, second) = (ptp.follow(here()), ptp.follow(here()));
    drop(first);
    assert!(lock(&ptp.shared.state).peers.contains_key(&here()));
    drop(second);
    assert!(lock(&ptp.shared.state).peers.is_empty());
}

#[test]
fn network_time_is_seconds_and_a_64_bit_fraction() {
    assert_eq!(
        NetworkTime::from_nanos(2_250_000_000),
        NetworkTime {
            seconds: 2,
            fraction: 1 << 62
        }
    );
    assert_eq!(
        NetworkTime::from_nanos(0),
        NetworkTime {
            seconds: 0,
            fraction: 0
        }
    );
}
