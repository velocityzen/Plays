//! End-to-end checks of the decoding engine against small files generated
//! with the `ffmpeg` command line tool. Without it they fail, rather than
//! pass having checked nothing.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ffmpeg_next::Rational;

use super::audio::{Mixer, SOURCE_CHANNELS};
use super::clock::Time;
use super::external;
use super::orientation::Orientation;
use super::output::{self, AudioOutput};
use super::picking::{Picked, Subtitles, Wanted};
use super::player::{Player, PlayerOptions};
use super::source::Source;
use super::tracks::TrackKind;
use crate::testing::{Gate, until};

mod limits;
pub(crate) mod made;
mod playlists;
use made::{in_own_folder, kept, made_from, made_in, media};
#[cfg(target_os = "macos")]
#[path = "mod+macos.rs"]
mod macos;
#[cfg(target_os = "macos")]
pub(super) use macos::{
    MASTERED_AT_1000_NITS, attached_peak, block_differences, converted_first_frame,
    decoded_first_frame, first_frame, hdr_media, hdr_media_in, lean,
};

pub(super) fn options(autoplay: bool, looping: bool) -> PlayerOptions {
    PlayerOptions {
        autoplay,
        looping,
        volume: 1.0,
        max_short_side: None,
        hardware_decoding: false,
        live_recording: crate::settings::Settings::default().live_recording(),
        wanted: Wanted::default(),
        tone: crate::media::picture::SharedTone::default(),
        filters: crate::media::filtering::SharedFilters::default(),
        prefetch: false,
        previews: true,
        time: crate::media::clock::Time::System,
    }
}

/// A decoder thread failing as a bug would, once the file is open: the block
/// says it can't play it, and stops waiting for more.
#[test]
fn a_decoder_thread_failing_says_so_and_stops_waiting() {
    let dir = crate::files::test_folder("decoder-panics");
    std::fs::create_dir_all(&dir).unwrap();
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let path = dir.join(format!("{}.mp4", super::decoder::PANICS_IN_DEMUX));
    std::fs::copy(fixtures.join("clip.mp4"), &path).unwrap();
    let mut player = Player::open(Source::File(path), None, options(true, false));
    until(|| player.error().is_some());
    assert!(player.is_known(), "it had opened");
    assert!(player.error().unwrap().contains("as the test asked"));
    assert!(!player.is_buffering());
    assert!(!player.tick().animate, "nothing more to draw");
}

/// Set to play as it opens, a player starts once what it plays from is
/// there, its clock moving from then; a seek then doesn't take that back,
/// and a pause does: played again, it waits for where it was sought to.
#[test]
fn a_player_starts_once_it_moves_and_a_seek_doesnt_take_that_back() {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mixer = Mixer::detached(48_000);
    let (options, time) = stepped_options(true, false);
    let mut player = Player::open(
        Source::File(fixtures.join("clip.mp4")),
        Some(mixer.clone()),
        options,
    );
    assert!(
        player.is_playing() && !player.has_started(),
        "nothing there yet"
    );
    let moving = |player: &mut Player| {
        until(|| {
            player.tick();
            !player.is_buffering()
        });
    };
    moving(&mut player);
    assert!(player.has_started());

    player.seek(1.0);
    assert!(
        player.is_buffering() && player.has_started(),
        "still started"
    );
    player.pause();
    assert!(!player.has_started());
    player.play();
    assert!(!player.has_started(), "waits for 1 s");
    moving(&mut player);
    assert!(player.has_started());
    let at = player.position();
    step(&mut player, &time, Duration::from_millis(100));
    assert!(
        player.position() > at,
        "moving: {at} s, then {} s",
        player.position()
    );
}

/// A paused player with its queues full lets its decode thread sleep,
/// rather than look for something to do hundreds of times a second: once
/// paused a while of its own time, it rests.
#[test]
fn a_paused_player_lets_its_decoder_sleep() {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mixer = Mixer::detached(48_000);
    let (options, time) = stepped_options(false, false);
    let mut player = Player::open(
        Source::File(fixtures.join("clip.mp4")),
        Some(mixer.clone()),
        options,
    );
    player.rest_after(Duration::from_secs(1), Duration::from_secs(60));
    until(|| {
        player.tick();
        player.frame_pts().is_some()
    });
    assert!(!player.is_resting(), "not paused a while yet");
    // The picture and sound queues fill, however long the machine takes:
    // nothing more comes of its decoder looking again.
    loop {
        let queued = (player.queued().len(), player.shared().queued_audio());
        player.decoder_looked_again();
        player.tick();
        if (player.queued().len(), player.shared().queued_audio()) == queued {
            break;
        }
    }
    // Then there's nothing to do, and its time moves on, its decoder
    // looking again at each step.
    let mut steps = 0;
    while !player.is_resting() && steps < 30 {
        time.step(Duration::from_millis(100));
        player.decoder_looked_again();
        player.tick();
        steps += 1;
    }
    // A second with nothing to do, from the step its queues were full.
    assert!(
        (10..=11).contains(&steps),
        "rested after {steps} steps of 100 ms"
    );
}

/// What a file holds is shared with whatever asks, every frame, not
/// copied for each; picking a track makes it anew, leaving what was handed
/// out as it was.
#[test]
fn what_a_file_holds_is_shared_not_copied() {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut player = Player::open(
        Source::File(fixtures.join("clip-subs.mkv")),
        Some(Mixer::detached(48_000)),
        options(false, false),
    );
    until(|| player.is_known());
    let first = player.info().unwrap();
    assert!(Arc::ptr_eq(&first, &player.info().unwrap()), "copied");
    assert!(player.has_video() && player.has_audio());
    assert_eq!(first.selected(TrackKind::Subtitle), None);

    player.select_track(TrackKind::Subtitle, Some(2));
    let picked = player.info().unwrap();
    assert!(!Arc::ptr_eq(&first, &picked));
    assert_eq!(picked.selected(TrackKind::Subtitle), Some(2));
    assert_eq!(
        first.selected(TrackKind::Subtitle),
        None,
        "what was handed out"
    );
}

/// HDR10 in 12-bit 4:4:4, as ProRes 4444 has it, grey of `luma` as a
/// 10-bit code all over; with `alpha`, its alpha, as 12-bit codes, 0 in
/// its first column, 2048 in its second, and 4095 in the rest.
pub(crate) fn grey_hdr10_444(luma: u16, alpha: bool) -> ffmpeg_next::frame::Video {
    use ffmpeg_next::util::{color, format::Pixel};
    ffmpeg_next::init().unwrap();
    let format = if alpha {
        Pixel::YUVA444P12LE
    } else {
        Pixel::YUV444P12LE
    };
    let mut frame = ffmpeg_next::frame::Video::new(format, 16, 16);
    frame.set_color_space(color::Space::BT2020NCL);
    frame.set_color_primaries(color::Primaries::BT2020);
    frame.set_color_transfer_characteristic(color::TransferCharacteristic::SMPTE2084);
    frame.set_color_range(color::Range::MPEG);
    for (plane, code) in [(0, luma * 4), (1, 2048), (2, 2048)] {
        for pair in ffmpeg_safe::plane_mut(&mut frame, plane)
            .unwrap()
            .0
            .as_chunks_mut::<2>()
            .0
        {
            *pair = code.to_le_bytes();
        }
    }
    if alpha {
        let (alpha, stride) = ffmpeg_safe::plane_mut(&mut frame, 3).unwrap();
        for row in alpha.chunks_mut(stride) {
            for (x, pair) in row.as_chunks_mut::<2>().0.iter_mut().take(16).enumerate() {
                *pair = [0u16, 2048].get(x).copied().unwrap_or(4095).to_le_bytes();
            }
        }
    }
    frame
}

/// What `read` gives, read while another thread holds `lock`: it mustn't
/// wait on it. The lock is let go of once `read` returns, or once a
/// thread waits on it, which fails.
pub(super) fn read_while_held<L: Send, T>(
    lock: &parking_lot::Mutex<L>,
    read: impl FnOnce() -> T,
) -> T {
    let (value, waited) = read_held(lock, read);
    assert!(!waited, "it waited on the lock held");
    value
}

/// What `read` gives, read while another thread holds `lock` till a
/// thread waits on it: it must wait on it, and is let in then. The lock
/// is let go of too once `read` returns, which fails.
pub(super) fn read_waiting_on_held<L: Send, T>(
    lock: &parking_lot::Mutex<L>,
    read: impl FnOnce() -> T,
) -> T {
    let (value, waited) = read_held(lock, read);
    assert!(waited, "it didn't wait on the lock held");
    value
}

/// What `read` gives, read while another thread holds `lock`, and whether
/// a thread waited on it: the lock is let go of once `read` returns, or
/// once a thread waits on it.
fn read_held<L: Send, T>(lock: &parking_lot::Mutex<L>, read: impl FnOnce() -> T) -> (T, bool) {
    let (held, holding) = std::sync::mpsc::channel();
    let read_out = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        let holder = scope.spawn(|| {
            let guard = lock.lock();
            held.send(()).unwrap();
            let waited = loop {
                if read_out.load(std::sync::atomic::Ordering::Acquire) {
                    break false;
                }
                if waited_on(lock) {
                    break true;
                }
                std::thread::yield_now();
            };
            drop(guard);
            waited
        });
        holding.recv().unwrap();
        let value = read();
        read_out.store(true, std::sync::atomic::Ordering::Release);
        (value, holder.join().unwrap())
    })
}

/// Whether a thread waits on `lock` now, asleep till it's let go of.
fn waited_on<L>(lock: &parking_lot::Mutex<L>) -> bool {
    use parking_lot_core::{DEFAULT_UNPARK_TOKEN, FilterOp};
    // SAFETY: the lock's raw mutex is only read for its address, where the
    // threads that wait on it sleep.
    let key = std::ptr::from_ref(unsafe { lock.raw() }).addr();
    // SAFETY: the first thread found asleep there stops the search, and
    // none is woken, so the lock goes on as it would.
    let found = unsafe {
        parking_lot_core::unpark_filter(key, |_| FilterOp::Stop, |_| DEFAULT_UNPARK_TOKEN)
    };
    found.have_more_threads
}

/// A read that takes no lock gives what it reads while another thread
/// holds the lock, which is let go of as it returns.
#[test]
fn a_read_while_a_lock_is_held_gives_what_it_reads() {
    let lock = parking_lot::Mutex::new(1);
    let other = parking_lot::Mutex::new(2);
    assert_eq!(read_while_held(&lock, || *other.lock()), 2);
    assert_eq!(*lock.lock(), 1, "let go of");
}

/// A read that waits on the lock held is caught at it, let in, and fails.
#[test]
#[should_panic(expected = "it waited on the lock held")]
fn a_read_that_waits_on_the_lock_held_fails() {
    let lock = parking_lot::Mutex::new(1);
    read_while_held(&lock, || *lock.lock());
}

/// A read that's to wait on the lock held is let in once it does, and
/// gives what it reads then.
#[test]
fn a_read_waiting_on_the_lock_held_is_let_in() {
    let lock = parking_lot::Mutex::new(1);
    assert_eq!(read_waiting_on_held(&lock, || *lock.lock()), 1);
}

/// A read that's to wait on the lock held, and doesn't, fails.
#[test]
#[should_panic(expected = "it didn't wait on the lock held")]
fn a_read_that_doesnt_wait_on_the_lock_held_fails() {
    let lock = parking_lot::Mutex::new(1);
    let other = parking_lot::Mutex::new(2);
    read_waiting_on_held(&lock, || *other.lock());
}

/// `options`, on a time the test steps, which it gives too.
pub(super) fn stepped_options(autoplay: bool, looping: bool) -> (PlayerOptions, Time) {
    let time = Time::stepped(Instant::now());
    let options = PlayerOptions {
        time: time.clone(),
        ..options(autoplay, looping)
    };
    (options, time)
}

/// Tick `player` till it has what's due in the next `by` of its time, or
/// a thread the test slowed takes its time (`Player::has_what_is_due`):
/// however long the machine takes. Where its sound or its picture has
/// ended and the file hasn't, its decoder may be between the two in the
/// round that ends them: it looks again first, so it's known whether the
/// file has ended too, or it has more to come.
pub(super) fn caught_up(player: &mut Player, by: Duration) {
    loop {
        crate::testing::until(|| {
            player.tick();
            player.has_what_is_due(by)
        });
        let shared = player.shared();
        if shared.eof() || !(shared.audio_ended() || shared.video_ended()) {
            return;
        }
        player.decoder_looked_again();
        player.tick();
        if player.has_what_is_due(by) {
            return;
        }
    }
}

/// Tick `player` till its decoder can do nothing more till its time
/// moves on: it takes the time a test slowed it by, or it has looked
/// again at all it has to do and waits. `done` looks at it after each
/// tick: whether it was done first.
pub(super) fn settled(player: &mut Player, done: &mut impl FnMut(&mut Player) -> bool) -> bool {
    let from = player.decoder_waits();
    // Rung, it looks again, from the wait it's in, or after the look it
    // may be in now. Rung again once it waits after that, it looks once
    // more, where it would otherwise wait out a whole wait first.
    player.shared().ring();
    let mut rung = false;
    loop {
        let seen = crate::testing::changes();
        player.tick();
        if done(player) {
            return true;
        }
        let waits = player.decoder_waits();
        if waits > from && !rung {
            player.shared().ring();
            rung = true;
        }
        if player.shared().taking() || waits >= from + 2 || player.error().is_some() {
            return false;
        }
        crate::testing::changed_since(seen);
    }
}

/// Tick `player` till its decoder has looked again at all it has to do,
/// as its time reads now (`settled`).
pub(super) fn looked_again(player: &mut Player) {
    settled(player, &mut |_| false);
}

/// Step `time`, which `player` plays by, on by `by` once its decoder has
/// looked again at all it has to do (`looked_again`), and tick it.
/// Stepped on in the middle of a packet, past its slowing, the decoder
/// would take the step as what decoding the packet took.
fn step_once_looked(player: &mut Player, time: &Time, by: Duration) {
    looked_again(player);
    time.step(by);
    player.tick();
}

/// Step `time`, which `player` plays by, on by `by` once it has what's
/// due in it (`step_once_looked`), and tick it.
pub(super) fn step(player: &mut Player, time: &Time, by: Duration) {
    caught_up(player, by);
    step_once_looked(player, time, by);
}

/// Play `player` on, `time` a step of `by` on at a time (`step`), till
/// `done`: whether it was within 10 seconds of it.
pub(super) fn play_until(
    player: &mut Player,
    time: &Time,
    by: Duration,
    mut done: impl FnMut(&mut Player) -> bool,
) -> bool {
    let steps = Duration::from_secs(10).div_duration_f64(by).ceil() as usize;
    for _ in 0..steps {
        step(player, time, by);
        if done(player) {
            return true;
        }
    }
    false
}

/// Step `time`, which `player` plays by, on by `by` once it has what's
/// due in it (`step`), as an output plays it: what `mixer` mixes for the
/// step as it starts, which it gives.
pub(super) fn step_heard(
    player: &mut Player,
    time: &Time,
    mixer: &Mixer,
    by: Duration,
) -> Vec<f32> {
    caught_up(player, by);
    let frames = (by.as_secs_f64() * f64::from(mixer.sample_rate())).round() as usize;
    let mut heard = vec![0.0; frames * SOURCE_CHANNELS];
    mixer.mix(&mut heard, 0.0, time.now());
    step_once_looked(player, time, by);
    heard
}

/// The times of the first `count` frames `player` shows as it plays on
/// `time`, each looked at by `check` as it's shown. Its time is stepped
/// on 5 ms at a time, each step once what's due in it is there (`step`),
/// so none is passed over. Fewer if it doesn't show that many in thirty
/// seconds of its time.
fn each_frame_shown(
    player: &mut Player,
    time: &Time,
    count: usize,
    mut check: impl FnMut(&Player, f64),
) -> Vec<f64> {
    let by = Duration::from_millis(5);
    let mut shown = Vec::new();
    player.tick();
    for _ in 0..6000 {
        if let Some(pts) = player.frame_pts()
            && shown.last() != Some(&pts)
        {
            check(player, pts);
            shown.push(pts);
        }
        if shown.len() == count {
            break;
        }
        step(player, time, by);
    }
    shown
}

#[test]
fn opens_and_seeks_video_accurately() {
    let path = media(
        "video.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=320x240:rate=25:duration=4",
            "-c:v",
            "libx264",
            "-g",
            "50",
            "-pix_fmt",
            "yuv420p",
        ],
    );
    let mut player = Player::open(Source::File(path), None, options(false, false));
    until(|| {
        player.tick();
        player.frame_pts().is_some()
    });
    let info = player.info().unwrap();
    assert!(info.has_video && !info.has_audio);
    assert_eq!(info.video_size, Some((320, 240)));
    assert!(
        (info.duration.unwrap() - 4.0).abs() < 0.1,
        "{:?}",
        info.duration
    );
    assert!(player.frame_pts().unwrap().abs() < 0.01);

    // 2.5 s is mid-GOP, so this has to decode forward from the keyframe at 0.
    for target in [2.5, 0.52, 3.9] {
        player.seek(target);
        until(|| {
            player.tick();
            player
                .frame_pts()
                .is_some_and(|pts| (pts - target).abs() < 0.045)
        });
    }
}

/// A file whose picture runs `picture` seconds and its sound `sound`, in
/// `container`, laid out as ffmpeg lays it out: a picture much shorter
/// than its sound comes after most of the sound.
fn ends_apart(picture: u32, sound: u32, container: &str) -> PathBuf {
    media(
        &format!("ends/picture-{picture}-sound-{sound}.{container}"),
        &[
            "-f",
            "lavfi",
            "-i",
            &format!("testsrc=size=160x120:rate=25:duration={picture}"),
            "-f",
            "lavfi",
            "-i",
            &format!("sine=frequency=440:sample_rate=48000:duration={sound}"),
            "-c:v",
            "libx264",
            "-c:a",
            "aac",
        ],
    )
}

/// A player of `path` that has opened it, the mixer it plays to, and the
/// time it plays by, which the test steps.
fn opened(path: PathBuf) -> (Player, Arc<Mixer>, Time) {
    let mixer = Mixer::patient(48_000);
    let (options, time) = stepped_options(true, false);
    let mut player = Player::open(Source::File(path), Some(mixer.clone()), options);
    until(|| {
        player.tick();
        player.info().is_some() && player.subtitles_settled()
    });
    (player, mixer, time)
}

/// A clip of `seconds` of picture with a tone beside it, `sound` passed
/// to ffmpeg for it: where it starts, or how it's timed.
fn with_sound(name: &str, seconds: u32, sound: &[&str]) -> PathBuf {
    let picture = format!("testsrc=size=160x120:rate=25:duration={seconds}");
    let mut args = vec!["-f", "lavfi", "-i", &picture];
    args.extend_from_slice(sound);
    args.extend_from_slice(&["-c:v", "libx264", "-c:a", "aac"]);
    media(name, &args)
}

/// The longest run of silence between the first sound heard and the last,
/// in frames, as the mixes it's given are heard in turn.
#[derive(Default)]
struct Silence {
    heard: bool,
    since: usize,
    longest: usize,
}

impl Silence {
    fn hear(&mut self, mix: &[f32]) {
        for frame in mix.as_chunks::<2>().0 {
            if frame[0] == 0.0 {
                self.since += 1;
            } else {
                if self.heard {
                    self.longest = self.longest.max(self.since);
                }
                (self.heard, self.since) = (true, 0);
            }
        }
    }
}

/// Play on for `seconds` of its time, a time the test steps, 10 ms at a
/// time (`step_heard`), as an output would: the frames shown, and the
/// longest run of silence between the first sound and the last, in
/// frames.
fn play_for(player: &mut Player, mixer: &Mixer, seconds: f64) -> (Vec<f64>, usize) {
    let mut shown = Vec::new();
    let mut silence = Silence::default();
    let mut note_shown = |player: &Player| {
        if let Some(pts) = player.frame_pts()
            && shown.last() != Some(&pts)
        {
            shown.push(pts);
        }
    };
    let time = player.shared().time().clone();
    let by = Duration::from_millis(10);
    player.tick();
    note_shown(player);
    for _ in 0..(seconds / by.as_secs_f64()).round() as usize {
        silence.hear(&step_heard(player, &time, mixer, by));
        note_shown(player);
    }
    (shown, silence.longest)
}

/// Whether a frame from `from` to `to` was shown.
fn showed(shown: &[f64], from: f64, to: f64) -> bool {
    shown.iter().any(|pts| (from..to).contains(pts))
}

#[test]
fn sound_starting_after_the_picture_waits_for_it_in_silence() {
    let path = with_sound(
        "with-late-sound.mkv",
        2,
        &[
            "-itsoffset",
            "1",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=1",
        ],
    );
    let (mut player, mixer, _) = opened(path);
    let (shown, _) = play_for(&mut player, &mixer, 0.8);
    assert!(
        showed(&shown, 0.2, 0.7),
        "the picture plays from the start: {shown:?}"
    );
}

/// A clip whose sound stops for a second, from 0.5 s to 1.5 s, as a
/// recording's can, while its picture plays on: a keyframe every 0.2 s,
/// so a seek into the gap reads no sound till it ends.
fn with_a_sound_gap() -> PathBuf {
    with_sound(
        "with-a-sound-gap-keyed.mkv",
        3,
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=2",
            "-af",
            "asetpts='if(gte(T,0.5),PTS+1/TB,PTS)'",
            "-g",
            "5",
        ],
    )
}

#[test]
fn a_gap_in_the_sound_plays_as_silence_and_the_picture_plays_through_it() {
    let (mut player, mixer, _) = opened(with_a_sound_gap());
    let (shown, longest) = play_for(&mut player, &mixer, 2.5);
    assert!(
        showed(&shown, 0.6, 0.9) && showed(&shown, 1.1, 1.4),
        "the picture plays through it: {shown:?}"
    );
    assert!(
        (40_000..56_000).contains(&longest),
        "a second of silence, not {longest} frames"
    );
}

#[test]
fn a_seek_into_a_gap_in_the_sound_plays_on_from_there() {
    let (mut player, mixer, _) = opened(with_a_sound_gap());
    player.seek(0.7);
    // Its clock held till it lands, reading on to where the sound comes
    // back, as long as the machine takes to: it plays on once it has.
    until(|| {
        player.tick();
        !player.is_buffering()
    });
    let (shown, _) = play_for(&mut player, &mixer, 0.7);
    assert!(
        showed(&shown, 0.9, 1.4),
        "the picture plays on from where it went: {shown:?}"
    );
}

#[test]
fn sound_without_gaps_plays_without_any() {
    let path = with_sound(
        "with-sound-whole.mkv",
        1,
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=1",
        ],
    );
    let (mut player, mixer, _) = opened(path);
    let (_, longest) = play_for(&mut player, &mixer, 0.8);
    assert!(longest < 8, "silent for {longest} frames in it");
}

/// A seek past where one stream ends, into the other's last seconds,
/// plays on to the end rather than waiting for the one that ended.
#[test]
fn plays_on_from_a_seek_past_where_one_stream_ends() {
    for (picture, sound) in [(3, 1), (1, 3)] {
        let (mut player, mixer, time) = opened(ends_apart(picture, sound, "mkv"));
        player.seek(2.0);
        let heard = drain_audio(&mut player, &time, &mixer, |_| false);
        assert!(
            !player.is_playing(),
            "picture {picture} s, sound {sound} s: still buffering: {}",
            player.is_buffering()
        );
        // The sound from 2 s on, where there is any.
        let left = if sound > 2 { 48_000 } else { 0 };
        assert!(
            (heard as i64 - left).abs() < 4_800,
            "picture {picture} s, sound {sound} s: heard {heard} frames"
        );
    }
}

/// A seek into one stream going on long after the other, further than is
/// read ahead, plays, though the file's end, where the other is known to
/// have ended, isn't read by then. In Matroska, a seek past where the
/// picture ends goes by the sound, which the picture's cues would skip.
#[test]
fn plays_from_a_seek_into_one_stream_going_on_long_after_the_other() {
    for (picture, sound, container) in [
        (1, 300, "mp4"),
        (400, 1, "mp4"),
        (1, 300, "mkv"),
        (400, 1, "mkv"),
    ] {
        let (mut player, mixer, time) = opened(ends_apart(picture, sound, container));
        player.seek(10.0);
        let [heard, _] = drain_each_side(&mut player, &time, &mixer, |player, _| {
            player.position() >= 10.5
        });
        // Where it was asked to, not on from where the file read next.
        assert!(
            (10.5..11.5).contains(&player.position())
                && player.is_playing()
                && !player.is_buffering(),
            "{container}, picture {picture} s, sound {sound} s: at {} s, buffering: {}",
            player.position(),
            player.is_buffering()
        );
        assert_eq!(
            heard > 0,
            sound > 10,
            "{container}, picture {picture} s, sound {sound} s: heard {heard} frames"
        );
    }
}

/// Played again once it has played out, it waits anew for its picture and
/// its sound, rather than taking them as ended still.
#[test]
fn played_again_waits_for_its_picture_and_its_sound() {
    let picture = media(
        "ends/picture-only.mkv",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=160x120:rate=25:duration=0.5",
            "-c:v",
            "libx264",
        ],
    );
    let sound = media(
        "ends/sound-only.wav",
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=0.25",
        ],
    );
    for path in [picture, sound] {
        let name = path.file_name().unwrap().display().to_string();
        let (mut player, mixer, time) = opened(path);
        drain_audio(&mut player, &time, &mixer, |_| false);
        assert!(player.has_played_out(), "{name}");
        player.play();
        until(|| {
            player.tick();
            !player.is_buffering()
        });
        let info = player.info().unwrap();
        if info.has_video {
            assert!(
                player.frame_pts().is_some_and(|pts| pts.abs() < 0.01),
                "{name}: showing {:?}",
                player.frame_pts()
            );
        }
        if info.has_audio {
            assert!(player.stats().queued_audio > 0.0, "{name}: nothing to play");
        }
    }
}

/// A stream whose sound ends before its picture plays on to the end,
/// neither waiting for more of the sound nor held each time there's none.
#[test]
fn streams_on_past_where_the_sound_ends() {
    let path = ends_apart(2, 1, "mkv");
    let addr = http::serve(path.parent().unwrap().to_path_buf(), None);
    let name = path.file_name().unwrap().to_str().unwrap();
    let source = Source::parse_url(&format!("http://{addr}/{name}")).unwrap();
    let mixer = Mixer::patient(48_000);
    let (options, time) = stepped_options(true, false);
    let mut player = Player::open(source, Some(mixer.clone()), options);
    let (mut started, mut held) = (false, 0);
    let [heard, _] = drain_each_side(&mut player, &time, &mixer, |player, _| {
        started |= !player.is_buffering();
        held += usize::from(started && player.is_buffering());
        false
    });
    assert!(
        !player.is_playing(),
        "still buffering: {}",
        player.is_buffering()
    );
    assert_eq!(held, 0, "held {held} times once going");
    assert!(
        (heard as i64 - 48_000).abs() < 4_800,
        "heard {heard} frames"
    );
}

/// What a file says of itself once opened, ticking it on till it does.
fn info_of(path: PathBuf) -> Arc<super::decoder::MediaInfo> {
    let mut player = Player::open(
        Source::File(path),
        Some(Mixer::detached(48_000)),
        options(false, false),
    );
    until(|| {
        player.tick();
        player.info().is_some()
    });
    player.info().unwrap()
}

const TAGS: [&str; 8] = [
    "-metadata",
    "title=Tone",
    "-metadata",
    "artist=Plays",
    "-metadata",
    "album=Fixtures",
    "-metadata",
    "album_artist=Various Artists",
];

/// A file's tags, and its sound's bits a sample where it keeps them.
#[test]
fn reads_a_songs_tags_and_bits() {
    let mut args = vec![
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:sample_rate=96000:duration=0.3",
        "-c:a",
        "flac",
        "-sample_fmt",
        "s32",
        "-bits_per_raw_sample",
        "24",
    ];
    args.extend(TAGS);
    let info = info_of(media("tags/tone.flac", &args));
    assert_eq!(info.title.as_deref(), Some("Tone"));
    assert_eq!(info.artist.as_deref(), Some("Plays"));
    assert_eq!(info.album.as_deref(), Some("Fixtures"));
    assert_eq!(info.album_artist.as_deref(), Some("Various Artists"));
    let audio = info.audio_details.as_ref().unwrap();
    assert_eq!((audio.bits, audio.sample_rate), (Some(24), 96_000));

    let lossy = info_of(media(
        "tags/tone.m4a",
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=0.3",
            "-c:a",
            "aac",
        ],
    ));
    assert_eq!(lossy.audio_details.as_ref().unwrap().bits, None);
    assert_eq!(lossy.title, None);
}

/// PCM keeps no count of its bits but its codec's own.
#[test]
fn reads_the_bits_of_pcm_from_its_codec() {
    let info = info_of(media(
        "tags/tone.wav",
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=0.3",
            "-c:a",
            "pcm_s16le",
        ],
    ));
    assert_eq!(info.audio_details.as_ref().unwrap().bits, Some(16));
}

/// Tags lose the spaces around them, and one of spaces alone is none.
#[test]
fn reads_tags_without_the_spaces_around_them() {
    let info = info_of(media(
        "tags/spaced.flac",
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=0.3",
            "-c:a",
            "flac",
            "-metadata",
            "title=  Tone ",
            "-metadata",
            "artist=   ",
        ],
    ));
    assert_eq!(
        (info.title.as_deref(), info.artist.as_deref()),
        (Some("Tone"), None)
    );
}

/// Ogg keeps a song's tags on its sound, not on the file.
#[test]
fn reads_the_tags_a_file_with_only_sound_keeps_on_it() {
    let mut args = vec![
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:sample_rate=48000:duration=0.3",
        "-c:a",
        "libopus",
    ];
    args.extend(TAGS);
    let info = info_of(media("tags/tone.opus", &args));
    assert_eq!(info.title.as_deref(), Some("Tone"));
    assert_eq!(info.artist.as_deref(), Some("Plays"));
    assert_eq!(info.album.as_deref(), Some("Fixtures"));
    assert_eq!(info.album_artist.as_deref(), Some("Various Artists"));
}

/// Names written in Windows-1252, not UTF-8, as a WAV's INFO and a
/// Matroska file's often are, read as what they say.
#[test]
fn reads_names_written_in_another_encoding() {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let song = info_of(fixtures.join("western-tags.wav"));
    assert_eq!(song.title.as_deref(), Some("Café"));

    let info = info_of(fixtures.join("western-tags.mkv"));
    assert_eq!(info.title.as_deref(), Some("Résumé"));
    let sound: Vec<_> = info
        .tracks(TrackKind::Audio)
        .map(|track| track.title.as_deref())
        .collect();
    assert_eq!(sound, [Some("Français")]);
    let chapters: Vec<_> = info
        .chapters
        .iter()
        .map(|chapter| chapter.title.as_deref())
        .collect();
    assert_eq!(chapters, [Some("Début"), Some("Fin de l'été")]);
}

/// A film's sound may be titled for what it is, such as "Stereo", which
/// isn't the film's title.
#[test]
fn takes_no_tags_from_a_films_sound() {
    let info = info_of(media(
        "tags/film.mkv",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=160x120:rate=25:duration=0.4",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=0.4",
            "-c:v",
            "libx264",
            "-c:a",
            "libopus",
            "-metadata:s:a:0",
            "title=Stereo",
            "-metadata:s:a:0",
            "artist=Sound Crew",
        ],
    ));
    assert!(info.has_video);
    assert_eq!(
        (info.title.as_deref(), info.artist.as_deref()),
        (None, None)
    );
}

/// A file whose colors FFmpeg has no names for, as a Matroska Colour element
/// can give them (primaries 15, transfer 40 and matrix 30, which the
/// demuxer passes on as they are), plays to the end with them unknown.
#[test]
fn plays_video_whose_colors_ffmpeg_has_no_names_for() {
    ffmpeg_next::init().unwrap();
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let source = Source::File(fixtures.join("clip-odd-colors.mkv"));
    let (options, time) = stepped_options(true, false);
    let mut player = Player::open(source, None, options);
    let mut last = None;
    play_until(&mut player, &time, Duration::from_millis(20), |player| {
        last = player.frame_pts().or(last);
        !player.is_playing()
    });
    assert!(player.error().is_none(), "{:?}", player.error());
    assert!(!player.is_playing(), "the player should get to the end");
    assert!(player.frame().is_some());
    assert!(last.is_some_and(|pts| pts > 1.5), "last frame at {last:?}");
    let info = player.info().unwrap();
    let video = info.video_details.as_ref().unwrap();
    assert_eq!(video.pixel_format, Some("yuv420p10le"));
    assert_eq!(
        (video.matrix, video.primaries, video.transfer),
        (None, None, None)
    );
}

/// Tick `player` till it's done buffering, which it is with its time
/// standing once what it reads comes.
fn buffered(player: &mut Player) {
    until(|| {
        player.tick();
        !player.is_buffering() || player.error().is_some()
    });
}

/// Play `player` on `time` till it stops (`drain_each_side`): the frames
/// heard on the left, not silent.
fn drain_audio(
    player: &mut Player,
    time: &Time,
    mixer: &Mixer,
    stop: impl Fn(usize) -> bool,
) -> usize {
    drain_each_side(player, time, mixer, |_, [left, _]| stop(left))[0]
}

/// Play `player` on, `time` stepped on a buffer of sound at a time as it
/// is mixed from `mixer` (`step_heard`), till it stops, or `stop` says to
/// with the player and what's been heard, or 30 seconds of its time pass:
/// the frames heard on the left and on the right, not silent. Its time
/// stands while it buffers (`buffered`).
fn drain_each_side(
    player: &mut Player,
    time: &Time,
    mixer: &Mixer,
    mut stop: impl FnMut(&Player, [usize; 2]) -> bool,
) -> [usize; 2] {
    let by = Duration::from_secs_f64(512.0 / f64::from(mixer.sample_rate()));
    let mut heard = [0; 2];
    player.tick();
    for _ in 0..(30.0 / by.as_secs_f64()) as usize {
        if !player.is_playing() || stop(player, heard) {
            break;
        }
        buffered(player);
        let mix = step_heard(player, time, mixer, by);
        for frame in mix.as_chunks::<2>().0 {
            for (side, sample) in frame.iter().enumerate() {
                heard[side] += usize::from(sample.abs() > 1e-6);
            }
        }
    }
    heard
}

#[test]
fn a_player_opened_louder_than_full_plays_at_full() {
    // An eighth of full scale, spread over two channels: 0.088 at its
    // loudest.
    let path = media(
        "volume-tone.wav",
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=1",
            "-ac",
            "2",
        ],
    );
    let silent = Player::open(
        Source::File(path.clone()),
        None,
        PlayerOptions {
            volume: -1.0,
            ..options(false, false)
        },
    );
    assert_eq!(silent.volume(), 0.0);
    drop(silent);

    let mixer = Mixer::patient(48_000);
    let (options, time) = stepped_options(true, false);
    let mut player = Player::open(
        Source::File(path),
        Some(mixer.clone()),
        PlayerOptions {
            volume: 3.0,
            ..options
        },
    );
    assert_eq!(player.volume(), 1.0);

    // A tenth of a second of it, heard.
    let (mut loudest, mut heard) = (0.0f32, 0);
    while heard < 4800 * 2 && player.is_playing() {
        for sample in step_heard(&mut player, &time, &mixer, Duration::from_millis(10)) {
            loudest = loudest.max(sample.abs());
            heard += usize::from(sample != 0.0);
        }
    }
    assert!(
        (0.08..0.1).contains(&loudest),
        "heard as it is, at {loudest}"
    );
}

#[test]
fn resamples_audio_and_stops_at_the_end() {
    let path = media(
        "tone.wav",
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=44100:duration=1",
            "-ac",
            "2",
        ],
    );
    let mixer = Mixer::patient(48_000);
    let (options, time) = stepped_options(true, false);
    let mut player = Player::open(Source::File(path), Some(mixer.clone()), options);
    let heard = drain_audio(&mut player, &time, &mixer, |_| false);
    assert!(!player.is_playing(), "player should stop at the end");
    // One second of audio, resampled from 44.1 kHz to 48 kHz.
    assert!((heard as i64 - 48_000).abs() < 480, "heard {heard} frames");
    drop(player);
    let _ = Arc::strong_count(&mixer);
}

/// Sound whose channels change partway, as a broadcast's may between a
/// programme and what comes between, plays on through the change.
#[test]
fn plays_on_when_the_sound_changes_its_channels() {
    let half = "sine=frequency=440:sample_rate=48000:duration=0.5";
    let args = |channels| ["-f", "lavfi", "-i", half, "-ac", channels, "-c:a", "aac"];
    let tone = |channels| {
        std::fs::read(media(&format!("channels/{channels}.aac"), &args(channels))).unwrap()
    };
    // ADTS gives the channels in each frame, so the two join as one: mono,
    // then stereo.
    let path = made_in(
        &kept(),
        "channels/mono-then-stereo.aac",
        &format!("{:?} then {:?}", args("1"), args("2")),
        |out| std::fs::write(out, [tone("1"), tone("2")].concat()).map_err(|err| err.to_string()),
    );
    let mixer = Mixer::patient(48_000);
    let (options, time) = stepped_options(true, false);
    let mut player = Player::open(Source::File(path), Some(mixer.clone()), options);
    let heard = drain_audio(&mut player, &time, &mixer, |_| false);
    assert!(!player.is_playing(), "player should stop at the end");
    // A second, and what the encoder adds before each half.
    assert!(
        (heard as i64 - 48_000).abs() < 4_800,
        "heard {heard} frames"
    );
}

/// Channels a file keeps in an uncommon order, the right before the
/// left, play on their own sides, all of the sound.
#[test]
fn plays_channels_kept_in_an_uncommon_order_on_their_sides() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/uncommon-order.mov");
    let mixer = Mixer::patient(48_000);
    let (options, time) = stepped_options(true, false);
    let mut player = Player::open(Source::File(path), Some(mixer.clone()), options);
    let [left, right] = drain_each_side(&mut player, &time, &mixer, |_, _| false);
    assert!(!player.is_playing(), "player should stop at the end");
    assert_eq!(left, 0, "the tone is on the right");
    // Half a second, resampled from 8 kHz to 48 kHz.
    assert!((right as i64 - 24_000).abs() < 240, "heard {right} frames");
}

#[test]
fn plays_on_in_time_with_no_device() {
    let path = media(
        "half.wav",
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=44100:duration=0.5",
            "-ac",
            "2",
        ],
    );
    // Plays nowhere until told where: nothing asks it for sound, but the
    // test mixes it as it steps its time on.
    let (options, time) = stepped_options(true, false);
    let mixer = output::mixer(1.0, time.clone());
    let _output = AudioOutput::with_mixer(mixer.clone());
    let mut player = Player::open(Source::File(path), Some(mixer.clone()), options);
    // All of it queued, with its time standing: its decoder no longer
    // holds the queue a mix reads, which the app's mixer would give up on
    // for a while, as it does on a device.
    until(|| {
        player.tick();
        player.shared().eof() || player.error().is_some()
    });
    let by = Duration::from_millis(10);
    let mut steps = 0;
    while player.is_playing() && steps < 1000 {
        step(&mut player, &time, by);
        mixer.mix_driven(by);
        steps += 1;
    }
    assert!(!player.is_playing(), "the player should get to the end");
    // Not run free, nor held: half a second of its time, 50 steps, and
    // one more to see it's played out.
    assert_eq!(steps, 51, "steps of 10 ms");
}

#[test]
fn loops_when_asked() {
    let path = media(
        "short.wav",
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=300:sample_rate=48000:duration=0.25",
            "-ac",
            "2",
        ],
    );
    let mixer = Mixer::patient(48_000);
    let (options, time) = stepped_options(true, true);
    let mut player = Player::open(Source::File(path), Some(mixer.clone()), options);
    let heard = drain_audio(&mut player, &time, &mixer, |heard| heard > 36_000);
    assert!(player.is_playing(), "looping player kept playing");
    assert!(
        heard > 36_000,
        "only heard {heard} frames; the file is 12000 long"
    );
}

/// The words of the subtitles showing now.
pub(super) fn subtitle_text(player: &Player) -> Vec<String> {
    player
        .subtitles()
        .iter()
        .flat_map(|cue| cue.texts.iter().map(|text| text.text.clone()))
        .collect()
}

/// Seek, and wait until the picture is there and the subtitles say `expected`.
pub(super) fn subtitles_at(player: &mut Player, time: f64, expected: &[&str]) -> Vec<String> {
    player.seek(time);
    until(|| {
        player.tick();
        player
            .frame_pts()
            .is_some_and(|pts| (pts - time).abs() < 0.045)
    });
    if expected.is_empty() {
        // Nothing showing is also how it starts, so give a wrong cue time
        // to turn up: the subtitles read before the picture a fifth of a
        // second on have been decoded by the time it is.
        until(|| {
            player
                .queued()
                .last()
                .is_some_and(|&last| last > time + 0.2)
        });
        player.tick();
    } else {
        until(|| {
            player.tick();
            subtitle_text(player) == expected
        });
    }
    subtitle_text(player)
}

/// A 4-second video with two audio tracks, English silence and a German
/// tone, and two subtitle tracks, English and French, neither a default.
fn tracks_media() -> PathBuf {
    let first = "1\n00:00:01,000 --> 00:00:02,500\n<i>Hello</i> there\n\n\
                 2\n00:00:03,000 --> 00:00:03,800\nSecond line\n";
    let second = "1\n00:00:01,000 --> 00:00:02,500\nBonjour\n";
    made_from(
        "ffmpeg",
        "tracks.mkv",
        &[("first.srt", first), ("second.srt", second)],
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=160x120:rate=25:duration=4",
            "-f",
            "lavfi",
            "-t",
            "4",
            "-i",
            "anullsrc=r=48000:cl=stereo",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=4",
            "-i",
            "first.srt",
            "-i",
            "second.srt",
            "-map",
            "0",
            "-map",
            "1",
            "-map",
            "2",
            "-map",
            "3",
            "-map",
            "4",
            "-c:v",
            "libx264",
            "-g",
            "25",
            "-pix_fmt",
            "yuv420p",
            // PCM, so the silent track is exactly silent.
            "-c:a",
            "pcm_s16le",
            "-c:s",
            "srt",
            "-metadata:s:a:0",
            "language=eng",
            "-metadata:s:a:1",
            "language=ger",
            "-metadata:s:s:0",
            "language=eng",
            "-metadata:s:s:0",
            "title=Full",
            "-metadata:s:s:1",
            "language=fre",
            "-disposition:s:0",
            "0",
            "-disposition:s:1",
            "0",
        ],
    )
}

/// Mix up to `buffers` buffers of 512 frames, until `enough` frames have
/// been heard; returns the non-silent frames heard. Each is mixed once
/// what's due in it is there (`caught_up`), however long the machine
/// takes to decode it, so this counts buffers rather than time.
pub(super) fn mix(player: &mut Player, mixer: &Mixer, buffers: usize, enough: usize) -> usize {
    let mut heard = 0;
    let mut buffer = vec![0.0f32; 512 * 2];
    let by = Duration::from_secs_f64(512.0 / f64::from(mixer.sample_rate()));
    for _ in 0..buffers {
        caught_up(player, by);
        mixer.mix(&mut buffer, 0.0, player.shared().time().now());
        heard += buffer
            .as_chunks::<2>()
            .0
            .iter()
            .filter(|f| f[0].abs() > 1e-6)
            .count();
        if heard >= enough {
            break;
        }
    }
    heard
}

/// Mix until `enough` non-silent frames have been heard, as long as a
/// slow machine takes to decode them, or `player` has no more to hear:
/// it stopped or failed, or all it has is queued and heard. Returns those
/// heard.
pub(super) fn mix_until(player: &mut Player, mixer: &Mixer, enough: usize) -> usize {
    let heard_out = |player: &Player| {
        let shared = player.shared();
        let all_heard = shared.eof() && shared.queued_audio() == 0.0;
        !player.is_playing() || player.error().is_some() || shared.audio().is_none() || all_heard
    };
    let mut heard = 0;
    while heard < enough && !heard_out(player) {
        heard += mix(player, mixer, 1, usize::MAX);
    }
    heard
}

#[test]
fn switches_audio_and_subtitle_tracks() {
    let path = tracks_media();
    let mixer = Mixer::detached(48_000);
    let mut player = Player::open(
        Source::File(path),
        Some(mixer.clone()),
        options(false, false),
    );
    until(|| {
        player.tick();
        player.frame_pts().is_some()
    });

    let info = player.info().unwrap();
    let audio: Vec<_> = info.tracks(TrackKind::Audio).map(|t| t.index).collect();
    let subtitles: Vec<_> = info.tracks(TrackKind::Subtitle).collect();
    assert_eq!(info.tracks(TrackKind::Video).count(), 1);
    assert_eq!(
        info.tracks(TrackKind::Audio)
            .enumerate()
            .map(|(i, t)| t.label(i + 1))
            .collect::<Vec<_>>(),
        ["English", "German"]
    );
    assert_eq!(subtitles.len(), 2);
    assert_eq!(subtitles[0].label(1), "English – Full");
    assert_eq!(subtitles[0].detail(), "SRT");
    let subtitles: Vec<_> = subtitles.iter().map(|t| t.index).collect();
    assert_eq!(info.audio_track, Some(audio[0]));
    assert_eq!(info.subtitle_track, None, "no subtitle track is a default");

    // The first audio track is silent, the second a tone.
    player.play();
    assert_eq!(
        mix(&mut player, &mixer, 40, usize::MAX),
        0,
        "the first track is silent"
    );
    assert!(player.is_playing() && player.position() < 1.0);
    player.select_track(TrackKind::Audio, Some(audio[1]));
    let heard = mix_until(&mut player, &mixer, 4800);
    assert!(
        heard >= 4800,
        "heard only {heard} frames of the second track"
    );
    assert_eq!(player.info().unwrap().audio_track, Some(audio[1]));
    player.pause();

    // Picked in the middle of a cue, it shows without a seek, which would
    // drop the frames queued.
    assert_eq!(subtitles_at(&mut player, 1.5, &[]), Vec::<String>::new());
    let serial = player.serial();
    player.select_track(TrackKind::Subtitle, Some(subtitles[0]));
    until(|| {
        player.tick();
        subtitle_text(&player) == ["Hello there"]
    });
    assert_eq!(player.serial(), serial, "picking subtitles seeked");
    assert_eq!(
        subtitles_at(&mut player, 1.5, &["Hello there"]),
        ["Hello there"]
    );
    let cues = player.subtitles();
    let spans = &cues[0].texts[0].spans;
    assert!(spans[0].italic && spans[0].len == "Hello".len() && !spans[1].italic);
    assert_eq!(subtitles_at(&mut player, 2.7, &[]), Vec::<String>::new());
    assert_eq!(
        subtitles_at(&mut player, 3.2, &["Second line"]),
        ["Second line"]
    );

    player.select_track(TrackKind::Subtitle, Some(subtitles[1]));
    assert_eq!(subtitles_at(&mut player, 1.2, &["Bonjour"]), ["Bonjour"]);
    assert_eq!(player.info().unwrap().subtitle_track, Some(subtitles[1]));

    player.select_track(TrackKind::Subtitle, None);
    assert!(subtitle_text(&player).is_empty());
    assert_eq!(subtitles_at(&mut player, 1.5, &[]), Vec::<String>::new());
    assert_eq!(player.info().unwrap().subtitle_track, None);
}

#[test]
fn a_dvds_subpictures_are_drawn_in_the_palette_of_the_ifo_beside_its_vob() {
    let dvd = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clip-dvdsub.mkv");
    let remux = "-map 0:v -map 0:s -c:v mpeg2video -c:s copy -f vob";
    let args: Vec<&str> = ["-i", dvd.to_str().unwrap()]
        .into_iter()
        .chain(remux.split(' '))
        .collect();
    let vob = media("clip-dvdsub.vob", &args);
    // A title set's, beside an IFO whose every color is CCIR's red.
    let folder = crate::files::test_folder("ifo-palette");
    std::fs::create_dir_all(&folder).unwrap();
    let title = folder.join("VTS_01_1.VOB");
    std::fs::copy(&vob, &title).unwrap();
    std::fs::write(
        folder.join("VTS_01_0.IFO"),
        subtitles::testing::ifo([81, 240, 90]),
    )
    .unwrap();
    let (mut player, _mixer, _) = opened(title);
    let info = player.info().unwrap();
    let track = info.tracks(TrackKind::Subtitle).next().unwrap().index;
    player.select_track(TrackKind::Subtitle, Some(track));
    player.seek(0.5);
    let mut pixels = Vec::new();
    until(|| {
        player.tick();
        let cues = player.subtitles();
        if let Some(bitmap) = cues.iter().flat_map(|cue| &cue.bitmaps).next() {
            pixels = bitmap.image.bgra().to_vec();
        }
        !pixels.is_empty()
    });
    let opaque: Vec<_> = pixels.chunks(4).filter(|pixel| pixel[3] == 255).collect();
    assert!(!opaque.is_empty());
    assert!(
        opaque
            .iter()
            .all(|pixel| pixel[2] > 0xF0 && pixel[1] < 0x10 && pixel[0] < 0x10),
        "{opaque:?}"
    );
}

/// `tracks_media` opened wanting `wanted`, once it's known: the audio and
/// subtitle tracks it plays.
/// A bitmap subtitle is placed on the size its track gives or, where it
/// gives none, as in a VOB, on the video's: in fractions of the picture.
#[test]
fn bitmap_subtitles_are_placed_on_the_size_they_are_drawn_for() {
    let sized = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clip-dvdsub.mkv");
    let remux = "-map 0:v -map 0:s -c:v mpeg2video -c:s copy -f vob";
    let args: Vec<&str> = ["-i", sized.to_str().unwrap()]
        .into_iter()
        .chain(remux.split(' '))
        .collect();
    let sizeless = media("clip-dvdsub.vob", &args);
    // Its cues: 80×16 at (40, 96), then at (40, 8), of 160×120.
    let placed = |top: f32| [40. / 160., top / 120., 80. / 160., 16. / 120.];
    for path in [sized, sizeless] {
        let (mut player, _mixer, _) = opened(path.clone());
        let info = player.info().unwrap();
        let track = info.tracks(TrackKind::Subtitle).next().unwrap().index;
        player.select_track(TrackKind::Subtitle, Some(track));
        player.seek(0.5);
        let mut rect = None;
        until(|| {
            player.tick();
            let cues = player.subtitles();
            rect = cues
                .iter()
                .flat_map(|cue| &cue.bitmaps)
                .map(|b| b.rect)
                .next();
            rect.is_some()
        });
        let rect = rect.unwrap();
        let at = |placed: [f32; 4]| rect.iter().zip(placed).all(|(a, b)| (a - b).abs() < 1e-3);
        assert!(
            at(placed(96.)) || at(placed(8.)),
            "{}: at {rect:?}",
            path.display()
        );
    }
}

fn opened_wanting(wanted: Wanted, mixer: &Arc<Mixer>) -> (Player, Option<usize>, Option<usize>) {
    let mut player = Player::open(
        Source::File(tracks_media()),
        Some(mixer.clone()),
        PlayerOptions {
            wanted,
            ..options(false, false)
        },
    );
    until(|| {
        player.tick();
        player.frame_pts().is_some() && player.subtitles_settled()
    });
    let info = player.info().unwrap();
    let (audio, subtitles) = (info.audio_track, info.subtitle_track);
    (player, audio, subtitles)
}

#[test]
fn opens_with_the_tracks_wanted() {
    // Video 0, English audio 1 and German 2, English subtitles 3 and
    // French 4.
    let mixer = Mixer::detached(48_000);
    let languages = |audio: &[&str], subtitles: &[&str]| Wanted {
        picked: Picked::default(),
        audio_languages: audio.iter().map(|&l| l.to_owned()).collect(),
        subtitle_languages: subtitles.iter().map(|&l| l.to_owned()).collect(),
        forced_language: None,
        added: Vec::new(),
    };
    let (_, audio, subtitles) = opened_wanting(Wanted::default(), &mixer);
    assert_eq!((audio, subtitles), (Some(1), None), "as the file has it");

    let (mut player, audio, subtitles) =
        opened_wanting(languages(&["ita", "ger"], &["fre"]), &mixer);
    assert_eq!((audio, subtitles), (Some(2), Some(4)), "German and French");
    player.play();
    let heard = mix_until(&mut player, &mixer, 4800);
    assert!(heard >= 4800, "the German tone: heard only {heard} frames");
    player.pause();
    assert_eq!(subtitles_at(&mut player, 1.2, &["Bonjour"]), ["Bonjour"]);
    drop(player);

    let mut picked = languages(&["ger"], &["fre"]);
    picked.picked = Picked {
        audio: Some(1),
        subtitles: Some(Subtitles::Track(3)),
    };
    let (_, audio, subtitles) = opened_wanting(picked.clone(), &mixer);
    assert_eq!((audio, subtitles), (Some(1), Some(3)), "as picked before");
    picked.picked.subtitles = Some(Subtitles::Off);
    let (_, audio, subtitles) = opened_wanting(picked, &mixer);
    assert_eq!((audio, subtitles), (Some(1), None), "hidden before");
}

/// Four seconds of video, English sound, and English PGS, not the
/// default: a box from 1 to 2, then a forced one from 3 to 4.
pub(crate) fn forced_media() -> PathBuf {
    let folder = crate::files::test_folder("forced-pgs");
    std::fs::create_dir_all(&folder).unwrap();
    let shape = ((100, 400), (200, 20));
    let sets = [
        subtitles::testing::pgs_shown((720, 480), shape, false, (1.0, 2.0)),
        subtitles::testing::pgs_shown((720, 480), shape, true, (3.0, 4.0)),
    ];
    let sup = folder.join("boxes.sup");
    std::fs::write(&sup, sets.concat()).unwrap();
    media(
        "forced.mkv",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=160x120:rate=25:duration=4",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=4",
            // At its own times, not moved to start at 0.
            "-itsoffset",
            "1",
            "-i",
            sup.to_str().unwrap(),
            "-map",
            "0",
            "-map",
            "1",
            "-map",
            "2",
            "-c:v",
            "libx264",
            "-g",
            "25",
            "-c:a",
            "aac",
            "-c:s",
            "copy",
            "-metadata:s:a:0",
            "language=eng",
            "-metadata:s:s:0",
            "language=eng",
            "-disposition:s:0",
            "0",
            "-f",
            "matroska",
        ],
    )
}

/// Whether a bitmap subtitle shows at `time`, sought to: looked at once
/// the picture there shows, and the subtitles read with the picture a
/// fifth of a second on are decoded.
fn pictures_at(player: &mut Player, time: f64) -> bool {
    player.seek(time);
    until(|| {
        player.tick();
        let landed = (player.frame_pts()).is_some_and(|pts| (pts - time).abs() < 0.045);
        landed && (player.queued().last()).is_some_and(|&last| last > time + 0.2)
    });
    player.tick();
    player.subtitles().iter().any(|cue| !cue.bitmaps.is_empty())
}

#[test]
fn where_nothing_else_shows_the_audios_pictures_show_their_forced_events_alone() {
    let mixer = Mixer::detached(48_000);
    let open = |wanted: Wanted| {
        let mut player = Player::open(
            Source::File(forced_media()),
            Some(mixer.clone()),
            PlayerOptions {
                wanted,
                ..options(false, false)
            },
        );
        until(|| {
            player.tick();
            player.frame_pts().is_some() && player.subtitles_settled()
        });
        player
    };
    let showing = |player: &Player| {
        let info = player.info().unwrap();
        (info.subtitle_track, info.forced_subtitles)
    };
    let mut player = open(Wanted::default());
    assert_eq!(showing(&player), (Some(2), true));
    assert!(pictures_at(&mut player, 3.5), "the forced one");
    assert!(!pictures_at(&mut player, 1.5), "not the other");
    assert!(player.show_forced(false));
    assert_eq!(showing(&player), (Some(2), false), "right away");
    assert!(!player.show_forced(false), "as it is");
    assert!(pictures_at(&mut player, 1.5), "all of them");
    assert!(player.show_forced(true));
    assert!(player.subtitles().is_empty(), "gone right away");
    assert!(!pictures_at(&mut player, 1.5), "alone again");
    // A track that can't play leaves them so.
    player.select_track(TrackKind::Subtitle, Some(99));
    until(|| {
        player.tick();
        showing(&player) == (Some(2), true)
    });
    player.select_track(TrackKind::Subtitle, None);
    assert_eq!(showing(&player), (None, false));
    assert!(!player.show_forced(true), "none show");
    // Picked again, whole.
    player.select_track(TrackKind::Subtitle, Some(2));
    assert!(pictures_at(&mut player, 1.5), "picked whole");
    assert_eq!(showing(&player), (Some(2), false));
    drop(player);

    let picked = |subtitles| Wanted {
        picked: Picked {
            audio: None,
            subtitles: Some(subtitles),
        },
        ..Wanted::default()
    };
    let mut whole = open(picked(Subtitles::Track(2)));
    assert_eq!(showing(&whole), (Some(2), false), "picked whole");
    assert!(pictures_at(&mut whole, 1.5));
    drop(whole);
    let alone = open(picked(Subtitles::Forced(2)));
    assert_eq!(showing(&alone), (Some(2), true), "picked alone");
    drop(alone);
    let off = open(picked(Subtitles::Off));
    assert_eq!(showing(&off), (None, false), "hidden");
}

#[test]
fn a_picture_file_gone_when_its_forced_events_turn_shows_nothing() {
    let folder = crate::files::test_folder("forced-beside");
    std::fs::create_dir_all(&folder).unwrap();
    let video = folder.join("beside.mkv");
    std::fs::copy(forced_media(), &video).unwrap();
    let shape = ((100, 400), (200, 20));
    let sets = [
        subtitles::testing::pgs_shown((720, 480), shape, false, (1.0, 2.0)),
        subtitles::testing::pgs_shown((720, 480), shape, true, (3.0, 4.0)),
    ];
    let sup = folder.join("beside.sup");
    std::fs::write(&sup, sets.concat()).unwrap();
    // After the video's own three streams.
    let file = 3;
    let mut player = Player::open(
        Source::File(video),
        Some(Mixer::detached(48_000)),
        PlayerOptions {
            wanted: Wanted {
                picked: Picked {
                    audio: None,
                    subtitles: Some(Subtitles::Track(file)),
                },
                ..Wanted::default()
            },
            ..options(false, false)
        },
    );
    let showing = |player: &mut Player| {
        player.tick();
        player
            .info()
            .map(|info| (info.subtitle_track, info.forced_subtitles))
    };
    until(|| showing(&mut player) == Some((Some(file), false)));

    std::fs::remove_file(&sup).unwrap();
    assert!(player.show_forced(true));
    until(|| showing(&mut player) == Some((None, false)));
}

/// Seek or skip, and wait until the picture and the playhead are at `expected`.
fn lands_at(player: &mut Player, go: impl FnOnce(&mut Player), expected: f64) -> (f64, f64) {
    go(player);
    until(|| {
        player.tick();
        !player.is_buffering()
            && player
                .frame_pts()
                .is_some_and(|pts| (pts - expected).abs() < 0.045)
    });
    (player.frame_pts().unwrap_or(f64::NAN), player.position())
}

/// Skips land on the time asked for when a keyframe is near before it, and
/// otherwise on the nearest keyframe their way, which shows at once.
#[test]
fn skips_land_on_keyframes_far_from_the_target() {
    for container in ["mkv", "mp4"] {
        let path = media(
            &format!("keyframes.{container}"),
            &[
                "-f",
                "lavfi",
                "-i",
                "testsrc=size=160x120:rate=25:duration=12",
                "-c:v",
                "libx264",
                "-x264-params",
                "keyint=100:min-keyint=100:scenecut=0",
                "-pix_fmt",
                "yuv420p",
            ],
        );
        let mut player = Player::open(Source::File(path), None, options(false, false));
        until(|| {
            player.tick();
            player.frame_pts().is_some()
        });
        let near = |(pts, position): (f64, f64), time: f64| {
            (pts - time).abs() < 0.045 && (position - time).abs() < 0.045
        };

        // Keyframes are at 0, 4 and 8 seconds.
        let landed = lands_at(&mut player, |p| p.seek(1.0), 1.0);
        assert!(
            near(landed, 1.0),
            "{container}: seek to 1 landed at {landed:?}"
        );
        let landed = lands_at(&mut player, |p| p.seek_by(2.0), 4.0);
        assert!(near(landed, 4.0), "{container}: 1+2 landed at {landed:?}");
        let landed = lands_at(&mut player, |p| p.seek_by(0.5), 4.5);
        assert!(near(landed, 4.5), "{container}: 4+0.5 landed at {landed:?}");
        let landed = lands_at(&mut player, |p| p.seek(11.0), 11.0);
        assert!(
            near(landed, 11.0),
            "{container}: seek to 11 landed at {landed:?}"
        );
        let landed = lands_at(&mut player, |p| p.seek_by(-1.5), 8.0);
        assert!(
            near(landed, 8.0),
            "{container}: 11-1.5 landed at {landed:?}"
        );
        let landed = lands_at(&mut player, |p| p.seek_by(-3.5), 4.5);
        assert!(near(landed, 4.5), "{container}: 8-3.5 landed at {landed:?}");
        // A seek is exact however far the keyframe.
        let landed = lands_at(&mut player, |p| p.seek(7.0), 7.0);
        assert!(
            near(landed, 7.0),
            "{container}: seek to 7 landed at {landed:?}"
        );
    }
}

/// Dragging the slider: each scrub queues the frame asked for, after the
/// keyframe it decodes from where that's far before it, nor any other on
/// its way, and nothing after it, with no sound; pressed or dragged on,
/// back or ahead, near or far. Letting go plays on as before.
#[test]
fn scrubbing_shows_the_frame_asked_for_alone() {
    let path = media(
        "scrub.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=160x120:rate=25:duration=12",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=12",
            "-c:v",
            "libx264",
            "-x264-params",
            "keyint=100:min-keyint=100:scenecut=0",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
        ],
    );
    let mixer = Mixer::detached(48_000);
    let mut player = Player::open(Source::File(path), Some(mixer), options(false, false));
    until(|| {
        player.tick();
        player.frame_pts().is_some() && !player.is_buffering()
    });
    assert!(player.stats().queued_audio > 0.0, "sound is decoded ahead");
    let near = |time: f64, expected: f64| (time - expected).abs() < 0.045;
    // Not ticked meanwhile, so all it queued is there to see.
    let scrub = |player: &mut Player, time: f64| {
        player.scrub(time);
        until(|| (player.queued().last()).is_some_and(|&last| near(last, time)));
        // Nothing more comes, its decoder done with all it has to do.
        player.decoder_looked_again();
        player.queued()
    };

    // Its frame, after its keyframe if that's queued.
    let queues = |queued: &[f64], key: Option<f64>, time: f64| match (key, queued) {
        (None, [own]) => near(*own, time),
        (Some(key), [first, own]) => near(*first, key) && near(*own, time),
        _ => false,
    };

    // Keyframes are at 0, 4 and 8 seconds. Pressed, as a click is.
    let queued = scrub(&mut player, 7.0);
    assert!(queues(&queued, Some(4.0), 7.0), "{queued:?}");
    player.tick();
    assert!(player.frame_pts().is_some_and(|pts| near(pts, 7.0)));
    assert!(player.queued().is_empty(), "the latest shows");
    assert!(!player.is_buffering());
    assert_eq!(player.stats().queued_audio, 0.0, "a scrub is silent");

    // Dragged on: past the keyframe at 8, but near, decoded on from 7;
    // back, from the keyframe at 4; on, decoded on; and far ahead, from
    // the keyframe at 8.
    for (time, key) in [
        (8.6, None),
        (7.5, Some(4.0)),
        (5.0, Some(4.0)),
        (6.5, None),
        (11.5, Some(8.0)),
    ] {
        let queued = scrub(&mut player, time);
        let queues = queues(&queued, key, time);
        assert!(queues, "a scrub to {time} queued {queued:?}");
        player.tick();
        assert!(player.frame_pts().is_some_and(|pts| near(pts, time)));
    }
    // Back onto a frame it showed: kept, it shows at once, and nothing's
    // decoded.
    player.scrub(7.0);
    assert!(player.frame_pts().is_some_and(|pts| near(pts, 7.0)));
    player.decoder_looked_again();
    assert!(
        player.queued().is_empty(),
        "nothing decoded: {:?}",
        player.queued()
    );

    // Let go: it reads ahead again, sound and all.
    let landed = lands_at(&mut player, |p| p.seek(5.0), 5.0);
    assert!(near(landed.0, 5.0) && near(landed.1, 5.0), "{landed:?}");
    until(|| {
        player.tick();
        player.stats().queued_audio > 0.0 && !player.queued().is_empty()
    });

    // Pressed again.
    let queued = scrub(&mut player, 3.0);
    assert!(queues(&queued, Some(0.0), 3.0), "{queued:?}");
}

/// A drag faster than frames decode: a scrub while the one before is
/// still decoding its way to its frame waits for it, and that frame shows
/// first, where it was thrown away and nothing showed till the mouse
/// stopped. Letting go waits for none, showing where it's let go.
#[test]
fn a_drag_faster_than_frames_decode_shows_the_frames_it_waits_for() {
    // A keyframe every 20 s, at 100 frames a second, each a reference:
    // decoding to one far from it takes a while.
    let path = media(
        "slow-to-scrub.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=1280x720:rate=100:duration=30",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-x264-params",
            "keyint=2000:min-keyint=2000:scenecut=0",
            "-pix_fmt",
            "yuv420p",
        ],
    );
    let (options, time) = stepped_options(false, false);
    let mut player = Player::open(Source::File(path), None, options);
    until(|| {
        player.tick();
        player.frame_pts().is_some() && !player.is_buffering()
    });
    let near = |time: f64, expected: f64| (time - expected).abs() < 0.015;

    // On its way from the keyframe at 0 to 19 s, a scrub to 25 s, far from
    // where decoding is, that would go to the keyframe at 20 s: the frame
    // it waited for, then its own. Its decoder is held at its first packet
    // on its way, its decoding slowed by an hour of its time, a time the
    // test steps, till the scrub to 25 s is sent.
    player.decoder_looked_again();
    player.shared().slow_decoding(Duration::from_secs(3600));
    player.scrub(19.0);
    until(|| player.seek_started() && player.shared().taking());
    player.scrub(25.0);
    player.shared().slow_decoding(Duration::ZERO);
    time.step(Duration::from_secs(3600));
    until(|| (player.queued().last()).is_some_and(|&last| near(last, 25.0)));
    // Each after its keyframe, at 0 and 20 s.
    let queued: Vec<f64> = (player.queued().into_iter())
        .filter(|&pts| !near(pts, 0.0) && !near(pts, 20.0))
        .collect();
    player.tick();
    assert!(player.frame_pts().is_some_and(|pts| near(pts, 25.0)));
    assert!(
        queued.len() == 2 && near(queued[0], 19.0),
        "never showed the frame of the scrub it waited for: {queued:?}"
    );

    // Let go while a scrub waits: where it's let go, the one waiting
    // forgotten.
    let on_its_way = |player: &mut Player, time: f64| {
        player.scrub(time);
        until(|| player.seek_started());
    };
    on_its_way(&mut player, 15.0);
    on_its_way(&mut player, 28.0);
    let landed = lands_at(&mut player, |p| p.seek(10.0), 10.0);
    assert!(near(landed.0, 10.0) && near(landed.1, 10.0), "{landed:?}");
}

/// A slow drag forward: scrubs a little ahead of the last, over and over,
/// through a clip whose sound comes in many small packets, 750 a second.
/// The sound isn't played while scrubbing, and what's queued of it, kept,
/// would fill what can be queued in 11 s and stop the picture being read:
/// it follows the slider all the way.
#[test]
fn a_slow_scrub_forward_follows_the_slider_all_the_way() {
    let path = media(
        "with-small-sound-packets.mkv",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=160x120:rate=25:duration=20",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:samples_per_frame=64:duration=20",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "pcm_s16le",
        ],
    );
    let mixer = Mixer::detached(48_000);
    let mut player = Player::open(Source::File(path), Some(mixer), options(false, false));
    until(|| {
        player.tick();
        player.frame_pts().is_some() && !player.is_buffering()
    });
    for step in 1..=36 {
        let time = f64::from(step) * 0.5;
        player.scrub(time);
        until(|| {
            player.tick();
            player
                .frame_pts()
                .is_some_and(|pts| (pts - time).abs() < 0.045)
        });
    }
}

/// Going back keeps the subtitles on screen, even one that started before
/// the keyframe the seek reads from, and one read again shows once.
#[test]
fn going_back_keeps_the_subtitles() {
    let srt = "1\n00:00:01,000 --> 00:00:02,000\nBefore\n\n\
               2\n00:00:03,500 --> 00:00:05,000\nAcross\n";
    let path = made_from(
        "ffmpeg",
        "across.mkv",
        &[("across.srt", srt)],
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=160x120:rate=25:duration=8",
            "-i",
            "across.srt",
            "-map",
            "0",
            "-map",
            "1",
            // Keyframes at 0 and 4 seconds.
            "-c:v",
            "libx264",
            "-x264-params",
            "keyint=100:min-keyint=100:scenecut=0",
            "-pix_fmt",
            "yuv420p",
            "-c:s",
            "srt",
        ],
    );
    let mut player = Player::open(Source::File(path), None, options(false, false));
    until(|| {
        player.tick();
        player.frame_pts().is_some()
    });
    let track = player
        .info()
        .unwrap()
        .tracks(TrackKind::Subtitle)
        .next()
        .unwrap()
        .index;
    player.select_track(TrackKind::Subtitle, Some(track));

    assert_eq!(subtitles_at(&mut player, 3.8, &["Across"]), ["Across"]);
    // From the keyframe at 4, the cue isn't read again, but it's kept.
    assert_eq!(subtitles_at(&mut player, 4.6, &["Across"]), ["Across"]);
    // A frame back, it stays on screen while the seek goes on.
    player.seek(4.56);
    assert_eq!(subtitle_text(&player), ["Across"], "blinked");
    assert_eq!(subtitles_at(&mut player, 4.56, &["Across"]), ["Across"]);
    // Read again from the keyframe at 0, each shows once.
    assert_eq!(subtitles_at(&mut player, 3.7, &["Across"]), ["Across"]);
    assert_eq!(subtitles_at(&mut player, 1.5, &["Before"]), ["Before"]);
    assert_eq!(subtitles_at(&mut player, 2.5, &[]), Vec::<String>::new());
}

#[test]
fn plays_subtitle_files_beside_the_video() {
    let english = "1\n00:00:01,000 --> 00:00:02,500\nHello from a file\n\n\
                   2\n00:00:03,000 --> 00:00:03,800\nSecond line\n";
    // Legacy encodings are common in subtitle files.
    let (russian, _, _) = encoding_rs::WINDOWS_1251
        .encode("1\n00:00:01,000 --> 00:00:02,500\nПривет из файла, как дела?\n");
    let clip = media(
        "beside/clip.mkv",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=160x120:rate=25:duration=4",
            "-c:v",
            "libx264",
            "-g",
            "25",
            "-pix_fmt",
            "yuv420p",
        ],
    );
    let files = [
        ("clip.en.srt", english.as_bytes()),
        ("clip.ru.srt", &russian),
    ];
    let path = in_own_folder(&clip, "beside", &files);
    let mut player = Player::open(Source::File(path), None, options(false, false));
    until(|| {
        player.tick();
        player.frame_pts().is_some() && player.subtitles_settled()
    });

    let info = player.info().unwrap();
    let subtitles: Vec<_> = info.tracks(TrackKind::Subtitle).collect();
    let labels: Vec<_> = subtitles
        .iter()
        .enumerate()
        .map(|(i, t)| (t.label(i + 1), t.detail()))
        .collect();
    assert_eq!(
        labels,
        [
            ("English".to_owned(), "SRT · External".to_owned()),
            ("Russian".to_owned(), "SRT · External".to_owned()),
        ]
    );
    let subtitles: Vec<_> = subtitles.iter().map(|t| t.index).collect();
    assert_eq!(
        info.subtitle_track,
        Some(subtitles[0]),
        "a file beside the video shows from the start"
    );

    assert_eq!(
        subtitles_at(&mut player, 3.2, &["Second line"]),
        ["Second line"]
    );
    // Back, and into a cue that started before the seek.
    assert_eq!(
        subtitles_at(&mut player, 2.0, &["Hello from a file"]),
        ["Hello from a file"]
    );
    assert_eq!(subtitles_at(&mut player, 2.7, &[]), Vec::<String>::new());

    player.select_track(TrackKind::Subtitle, Some(subtitles[1]));
    assert_eq!(
        subtitles_at(&mut player, 1.5, &["Привет из файла, как дела?"]),
        ["Привет из файла, как дела?"]
    );
    assert_eq!(player.info().unwrap().subtitle_track, Some(subtitles[1]));
}

/// An 8-second video at 25 frames a second, `clip.mkv`, in `dir`.
fn clip_at_25(dir: &str) -> PathBuf {
    media(
        &format!("{dir}/clip.mkv"),
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=160x120:rate=25:duration=8",
            "-c:v",
            "libx264",
            "-g",
            "25",
            "-pix_fmt",
            "yuv420p",
        ],
    )
}

/// Seek to `time`, till a bitmap subtitle shows there.
fn picture_shows_at(player: &mut Player, time: f64) {
    player.seek(time);
    until(|| {
        player.tick();
        player.subtitles().iter().any(|cue| !cue.bitmaps.is_empty())
    });
}

#[test]
fn each_language_of_a_vobsub_index_beside_the_video_plays() {
    let clip = clip_at_25("idx");
    // Two streams of the same pictures, each in packs of its own.
    let dvd = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clip-dvdsub.mkv");
    let pictures = media(
        "idx/clip.sub",
        &[
            "-i",
            dvd.to_str().unwrap(),
            "-map",
            "0:s",
            "-map",
            "0:s",
            "-c:s",
            "copy",
            "-f",
            "vob",
        ],
    );
    // English's at half a second and one and a half, German's three later.
    let index = "# VobSub index file, v7\nsize: 160x120\n\n\
                 id: en, index: 0\n\
                 timestamp: 00:00:00:500, filepos: 000000000\n\
                 timestamp: 00:00:01:500, filepos: 000001000\n\n\
                 id: de, index: 1\n\
                 timestamp: 00:00:04:500, filepos: 000000800\n\
                 timestamp: 00:00:05:500, filepos: 000001800\n";
    let files = [
        ("clip.idx", index.as_bytes().to_vec()),
        ("clip.sub", std::fs::read(pictures).unwrap()),
    ];
    let (mut player, _mixer, _) = opened(in_own_folder(&clip, "vobsub-languages", &files));
    let info = player.info().unwrap();
    let tracks: Vec<_> = info.tracks(TrackKind::Subtitle).cloned().collect();
    let labels: Vec<_> = tracks.iter().map(|track| track.label(0)).collect();
    assert_eq!(labels, ["English", "German"]);
    player.select_track(TrackKind::Subtitle, Some(tracks[1].index));
    picture_shows_at(&mut player, 4.6); // German's
    player.select_track(TrackKind::Subtitle, Some(tracks[0].index));
    picture_shows_at(&mut player, 0.6); // English's
}

#[test]
fn microdvd_beside_the_video_is_timed_in_its_frames() {
    let clip = clip_at_25("microdvd");
    // Frame 51 is 2.04 seconds in at 25 a second, 2.127 at 23.976.
    let lines = "{51}{100}Frames\n{150}{175}More\n{200}{225}And more\n";
    let path = in_own_folder(&clip, "microdvd-beside", &[("clip.sub", lines)]);
    let (mut player, _mixer, _) = opened(path);
    let info = player.info().unwrap();
    let track = info.tracks(TrackKind::Subtitle).next().unwrap().index;
    player.select_track(TrackKind::Subtitle, Some(track));
    assert_eq!(subtitles_at(&mut player, 2.08, &["Frames"]), ["Frames"]);
}

#[test]
fn each_language_of_a_sami_file_beside_the_video_shows_its_own() {
    let clip = clip_at_25("sami");
    let sami = "<SAMI>\n<HEAD>\n<STYLE TYPE=\"text/css\">\n<!--\n\
                .KRCC { Name: Korean; lang: ko-KR; }\n\
                .ENCC { Name: English; lang: en-US; }\n\
                -->\n</STYLE>\n</HEAD>\n<BODY>\n\
                <SYNC Start=1000><P Class=KRCC>안녕<P Class=ENCC>Hello\n\
                <SYNC Start=2000><P Class=ENCC>&nbsp;\n\
                <SYNC Start=3000><P Class=KRCC>&nbsp;<P Class=ENCC>Bye\n\
                </BODY>\n</SAMI>\n";
    let path = in_own_folder(&clip, "sami-languages", &[("clip.smi", sami)]);
    let (mut player, _mixer, _) = opened(path);
    let info = player.info().unwrap();
    let tracks: Vec<_> = info.tracks(TrackKind::Subtitle).cloned().collect();
    let labels: Vec<_> = tracks.iter().map(|track| track.label(0)).collect();
    assert_eq!(labels, ["Korean (KR)", "English (US)"]);
    // Korean's still shows once English's clears.
    player.select_track(TrackKind::Subtitle, Some(tracks[0].index));
    assert_eq!(subtitles_at(&mut player, 2.5, &["안녕"]), ["안녕"]);
    player.select_track(TrackKind::Subtitle, Some(tracks[1].index));
    assert_eq!(subtitles_at(&mut player, 1.5, &["Hello"]), ["Hello"]);
    assert_eq!(subtitles_at(&mut player, 2.5, &[]), Vec::<String>::new());
    assert_eq!(subtitles_at(&mut player, 3.5, &["Bye"]), ["Bye"]);
}

/// Have the subtitle file at `path` wait to open till the gate given is
/// opened, as on a share slow to answer.
pub(crate) fn held_open(path: PathBuf) -> Arc<Gate> {
    let gate = Arc::new(Gate::default());
    (external::slow::HELD.lock().unwrap()).push((path, gate.clone()));
    gate
}

/// A 10-second video, `clip.mkv`, with `files` beside it (name and what it
/// says), in a folder of the test's own, `dir`.
pub(super) fn video_with_subtitle_files(dir: &str, files: &[(&str, &str)]) -> PathBuf {
    let clip = media(
        &format!("{dir}/clip.mkv"),
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=160x120:rate=25:duration=10",
            "-c:v",
            "libx264",
            "-g",
            "25",
            "-pix_fmt",
            "yuv420p",
        ],
    );
    let files: Vec<_> = files
        .iter()
        .map(|(name, text)| (*name, format!("1\n00:00:00,500 --> 00:00:09,500\n{text}\n")))
        .collect();
    in_own_folder(&clip, dir, &files)
}

#[test]
fn keeps_playing_while_a_subtitle_file_is_read() {
    let path = video_with_subtitle_files(
        "slow-to-read",
        &[("clip.en.srt", "Hello"), ("clip.fr.srt", "Bonjour")],
    );
    // The French file held unread till the test lets it be, as on a share
    // far away.
    let unread = Arc::new(Gate::default());
    let french = path.with_file_name("clip.fr.srt");
    (external::slow::HELD_UNREAD.lock().unwrap()).push((french, unread.clone()));
    let (options, time) = stepped_options(true, false);
    let mut player = Player::open(Source::File(path), None, options);
    let hello = play_until(&mut player, &time, Duration::from_millis(40), |player| {
        subtitle_text(player) == ["Hello"]
    });
    assert!(hello, "{:?}", subtitle_text(&player));
    let subtitles: Vec<_> = player
        .info()
        .unwrap()
        .tracks(TrackKind::Subtitle)
        .map(|track| track.index)
        .collect();

    player.select_track(TrackKind::Subtitle, Some(subtitles[1]));
    unread.wait_reached(1);
    let from = player.frame_pts().unwrap();
    let clock_from = player.position();
    // A second of its time goes by with the file unread: the picture
    // plays on with the clock. Held up for the file, it would stand still.
    let on = play_until(&mut player, &time, Duration::from_millis(40), |player| {
        player.position() - clock_from >= 1.0
    });
    assert!(on, "its clock stood at {}", player.position());
    let played = player.frame_pts().unwrap() - from;
    let clocked = player.position() - clock_from;
    assert!(
        (played - clocked).abs() < 0.1,
        "played {played:.2}s of {clocked:.2} while it was read"
    );
    assert_eq!(player.info().unwrap().subtitle_track, Some(subtitles[1]));
    assert_eq!(unread.reached(), 1, "still unread");

    unread.open();
    let bonjour = play_until(&mut player, &time, Duration::from_millis(40), |player| {
        subtitle_text(player) == ["Bonjour"]
    });
    assert!(bonjour, "{:?}", subtitle_text(&player));
}

/// Subtitles picked that can't play, a file gone since it was found or
/// a stream the file doesn't have, leave those that played, and the
/// tracks say so once they've been tried.
#[test]
fn subtitles_that_cant_play_leave_those_that_played() {
    let path = video_with_subtitle_files(
        "gone-before-read",
        &[("clip.en.srt", "Hello"), ("clip.fr.srt", "Bonjour")],
    );
    let (options, time) = stepped_options(true, false);
    let mut player = Player::open(Source::File(path.clone()), None, options);
    let hello = play_until(&mut player, &time, Duration::from_millis(40), |player| {
        subtitle_text(player) == ["Hello"]
    });
    assert!(hello, "{:?}", subtitle_text(&player));
    let subtitles: Vec<_> = player
        .info()
        .unwrap()
        .tracks(TrackKind::Subtitle)
        .map(|track| track.index)
        .collect();
    let shown = |player: &Player| player.info().unwrap().subtitle_track;

    std::fs::remove_file(path.with_file_name("clip.fr.srt")).unwrap();
    player.select_track(TrackKind::Subtitle, Some(subtitles[1]));
    assert_eq!(shown(&player), Some(subtitles[1]), "at once");
    until(|| {
        player.tick();
        shown(&player) == Some(subtitles[0])
    });

    player.select_track(TrackKind::Subtitle, Some(99));
    until(|| {
        player.tick();
        shown(&player) == Some(subtitles[0])
    });
    assert_eq!(subtitle_text(&player), ["Hello"]);
}

/// A second of sound, `dir/tone.m4a` in `plays-tests`, with a picture of
/// `own` size in its tags, if any, as cover art.
fn sound_in(dir: &str, own: Option<&str>) -> PathBuf {
    let tone = "sine=frequency=440:sample_rate=48000:duration=1";
    match own {
        None => media(
            &format!("{dir}/tone.m4a"),
            &["-f", "lavfi", "-i", tone, "-c:a", "aac"],
        ),
        Some(size) => media(
            &format!("{dir}/tone.m4a"),
            &[
                "-f",
                "lavfi",
                "-i",
                tone,
                "-f",
                "lavfi",
                "-i",
                &format!("color=c=blue:size={size}"),
                "-frames:v",
                "1",
                "-map",
                "0:a",
                "-map",
                "1:v",
                "-c:a",
                "aac",
                "-c:v",
                "png",
                "-disposition:v:0",
                "attached_pic",
            ],
        ),
    }
}

/// A picture of `size`, `dir/name` in `plays-tests`, in the format its
/// extension says.
pub(super) fn picture_in(dir: &str, name: &str, size: &str) -> PathBuf {
    media(
        &format!("{dir}/{name}"),
        &[
            "-f",
            "lavfi",
            "-i",
            &format!("color=c=red:size={size}"),
            "-frames:v",
            "1",
        ],
    )
}

/// The size of the cover `player` shows, once it shows one.
pub(super) fn cover_size(player: &mut Player) -> Option<(i32, i32)> {
    until(|| {
        player.tick();
        player.cover().is_some()
    });
    player.cover().map(|cover| {
        let size = cover.size(0);
        (size.width.0, size.height.0)
    })
}

#[test]
fn sound_with_no_cover_of_its_own_shows_the_one_beside_it() {
    for (dir, name) in [
        ("cover-png", "cover.png"),
        ("cover-jpg", "Cover.JPG"),
        ("cover-tiff", "cover.tiff"),
    ] {
        let path = sound_in(dir, None);
        picture_in(dir, name, "64x48");
        let mut player = Player::open(
            Source::File(path),
            Some(Mixer::detached(48_000)),
            options(false, false),
        );
        assert_eq!(cover_size(&mut player), Some((64, 48)), "{name}");
    }

    // Scaled down as video is.
    let path = sound_in("cover-png", None);
    let options = PlayerOptions {
        max_short_side: Some(24),
        ..options(false, false)
    };
    let mut player = Player::open(Source::File(path), Some(Mixer::detached(48_000)), options);
    assert_eq!(cover_size(&mut player), Some((32, 24)));
}

#[test]
fn sound_with_a_cover_of_its_own_shows_that_one() {
    // Large, so slower to decode than the one beside it, which would show
    // first were it looked for.
    let path = sound_in("cover-own-large", Some("2400x1600"));
    picture_in("cover-own-large", "cover.png", "64x48");
    let mut player = Player::open(
        Source::File(path),
        Some(Mixer::detached(48_000)),
        options(false, false),
    );
    assert_eq!(cover_size(&mut player), Some((2400, 1600)));
    assert!(player.cover_known());
}

/// Once `player` has looked for its cover, found or not, the cover it
/// shows then.
fn cover_once_known(player: &mut Player) -> Option<(i32, i32)> {
    until(|| {
        player.tick();
        player.cover_known()
    });
    player.cover().map(|cover| {
        let size = cover.size(0);
        (size.width.0, size.height.0)
    })
}

#[test]
fn a_player_knows_its_cover_once_it_has_looked_found_or_not() {
    // A picture beside a sound, as music folders have it.
    let dir = crate::files::test_folder("cover-known");
    std::fs::create_dir_all(&dir).unwrap();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let picture = root.join("resources/macos/dmg-background.tiff");
    std::fs::copy(picture, dir.join("cover.tiff")).unwrap();
    let covered = dir.join("tone.m4a");
    std::fs::copy(crate::testing::fixture("tone.m4a"), &covered).unwrap();

    for (path, cover) in [
        (covered, Some((640, 400))),
        // Sound with none beside it, and video.
        (crate::testing::fixture("tone.m4a"), None),
        (crate::testing::fixture("clip.mp4"), None),
    ] {
        let mut player = Player::open(
            Source::File(path.clone()),
            Some(Mixer::detached(48_000)),
            options(false, false),
        );
        assert_eq!(cover_once_known(&mut player), cover, "{}", path.display());
    }
}

#[test]
fn video_shows_no_cover_beside_it() {
    let path = media(
        "cover-video/clip.mkv",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=160x120:rate=25:duration=1",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
        ],
    );
    picture_in("cover-video", "cover.png", "64x48");
    let mut player = Player::open(Source::File(path), None, options(false, false));
    until(|| {
        player.tick();
        player.frame_pts().is_some()
    });
    // Done looking, as sound is once the cover beside it shows.
    assert_eq!(cover_once_known(&mut player), None);
}

#[test]
fn reports_unplayable_files() {
    let path = std::env::temp_dir().join(format!("plays-not-media-{}.txt", std::process::id()));
    std::fs::write(&path, "definitely not a video").unwrap();
    ffmpeg_next::init().unwrap();
    let mut player = Player::open(Source::File(path.clone()), None, options(true, false));
    until(|| {
        player.tick();
        player.error().is_some()
    });
    std::fs::remove_file(path).ok();
}

/// `whole` cut off halfway, as a download stopped short, in `folder`.
fn cut_in_half(whole: &std::path::Path, folder: &std::path::Path) -> PathBuf {
    let bytes = std::fs::read(whole).unwrap();
    let cut = folder.join(whole.file_name().unwrap());
    std::fs::write(&cut, &bytes[..bytes.len() / 2]).unwrap();
    cut
}

/// A file cut short, its index first, plays to where it stops, short of
/// the length it says, and plays out there; sought past there, it plays
/// out too, rather than waiting for what isn't there.
#[test]
fn a_file_cut_short_plays_to_where_it_stops_and_out() {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let clip = fixtures.join("clip.mp4");
    let index_first = media(
        "cut-short/clip.mp4",
        &[
            "-i",
            clip.to_str().unwrap(),
            "-c",
            "copy",
            "-movflags",
            "+faststart",
        ],
    );
    let folder = crate::files::test_folder("cut-in-half");
    std::fs::create_dir_all(&folder).unwrap();
    for whole in [index_first, fixtures.join("clip-opus.mkv")] {
        let cut = cut_in_half(&whole, &folder);
        let (options, time) = stepped_options(true, false);
        let mut player = Player::open(Source::File(cut), None, options);
        let played_out = |player: &mut Player| {
            play_until(player, &time, Duration::from_millis(40), |player| {
                player.has_played_out()
            })
        };
        assert!(played_out(&mut player), "{} plays out", whole.display());
        let (shown, at) = (player.frame_pts().unwrap(), player.position());
        assert!(
            shown > 0.5 && at < 1.2 && player.duration().unwrap() > 1.9,
            "{} played to {shown} s, out at {at} s",
            whole.display()
        );
        player.seek(1.5);
        player.play();
        assert!(played_out(&mut player), "{} sought past", whole.display());
        assert_eq!(player.error(), None);
    }
}

/// An MP4 cut short before its index, which comes last, can't be played,
/// and says so.
#[test]
fn an_mp4_cut_short_before_its_index_says_it_cant_be_played() {
    let folder = crate::files::test_folder("cut-before-index");
    std::fs::create_dir_all(&folder).unwrap();
    let cut = cut_in_half(&crate::testing::fixture("clip.mp4"), &folder);
    let mut player = Player::open(Source::File(cut), None, options(true, false));
    until(|| {
        player.tick();
        player.error().is_some()
    });
    assert!(player.error().unwrap().contains("could not open"));
    assert!(!player.is_buffering() && player.frame_pts().is_none());
}

/// A file that says to turn its pictures (as phones do) reports which way up
/// they go, and is sized as decoded.
#[test]
fn reports_the_streams_orientation() {
    let upright = media(
        "orientation-source.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=320x240:rate=25:duration=1",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
        ],
    );
    let upright = upright.to_str().unwrap();
    // A quarter turn counterclockwise, then mirrored, with the pictures as
    // they were.
    let path = media(
        "orientation.mp4",
        &[
            "-display_rotation",
            "90",
            "-display_hflip",
            "-i",
            upright,
            "-c",
            "copy",
        ],
    );
    let mut player = Player::open(Source::File(path), None, options(false, false));
    until(|| {
        player.tick();
        player.frame_pts().is_some()
    });
    let info = player.info().unwrap();
    assert_eq!(info.video_size, Some((320, 240)));
    assert_eq!(
        info.orientation,
        Orientation::new(-1, false).flipped_horizontally()
    );
}

/// Delaying the sound moves the picture, and the playhead, ahead of it:
/// the sound plays on as it was.
#[test]
fn delays_the_sound_against_the_picture() {
    let path = media(
        "sync.mkv",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=160x120:rate=25:duration=4",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=4",
            "-c:v",
            "libx264",
            "-g",
            "25",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "pcm_s16le",
            "-ac",
            "2",
        ],
    );
    let mixer = Mixer::patient(48_000);
    let (options, time) = stepped_options(false, false);
    let mut player = Player::open(Source::File(path), Some(mixer.clone()), options);
    until(|| {
        player.tick();
        player.frame_pts().is_some()
    });
    player.set_audio_delay(2.0);
    assert_eq!(player.audio_delay(), 2.0);
    player.play();
    let heard = drain_audio(&mut player, &time, &mixer, |heard| heard >= 24_000);
    let heard = heard as f64 / 48_000.0;
    let ahead = player.position() - heard;
    assert!(
        (ahead - 2.0).abs() < 0.1,
        "the playhead is {ahead:.3} s ahead of the sound"
    );
    assert!(
        player.frame_pts().is_some_and(|pts| pts > heard + 1.8),
        "the picture is ahead too: {:?}",
        player.frame_pts()
    );
    player.set_audio_delay(-60.0);
    assert_eq!(player.audio_delay(), -super::player::MAX_AUDIO_DELAY);
}

/// A subtitle delay moves when cues show, and seeking keeps it: a seek
/// lands on a cue that is over by its own time but not as delayed.
#[test]
fn delays_subtitles_against_the_picture() {
    let clip = media(
        "delay/clip.mkv",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=160x120:rate=25:duration=4",
            "-c:v",
            "libx264",
            "-g",
            "25",
            "-pix_fmt",
            "yuv420p",
        ],
    );
    let srt = "1\n00:00:01,000 --> 00:00:02,000\nRight on time\n";
    let path = in_own_folder(&clip, "delay", &[("clip.srt", srt)]);
    let mut player = Player::open(Source::File(path), None, options(false, false));
    until(|| {
        player.tick();
        player.frame_pts().is_some()
    });
    let cue = ["Right on time"];
    let none = Vec::<String>::new();
    assert_eq!(subtitles_at(&mut player, 1.5, &cue), cue);

    player.set_subtitle_delay(1.0);
    assert_eq!(subtitles_at(&mut player, 1.5, &[]), none);
    assert_eq!(subtitles_at(&mut player, 2.8, &cue), cue);
    assert_eq!(subtitles_at(&mut player, 3.1, &[]), none);

    player.set_subtitle_delay(-0.8);
    assert_eq!(subtitles_at(&mut player, 0.5, &cue), cue);
    assert_eq!(subtitles_at(&mut player, 1.5, &[]), none);
}

/// Subtitles timed for a video of another frame rate show at their speed,
/// the video's own read whole, as they show sooner or later than their
/// packets come; then at their delay; and as they're timed again.
#[test]
fn shows_subtitles_at_their_speed_then_their_delay() {
    use super::fitting::{Speed, speeds};
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut player = Player::open(
        Source::File(fixtures.join("clip-subs.mkv")),
        None,
        options(false, false),
    );
    until(|| {
        player.tick();
        player.frame_pts().is_some()
    });
    player.select_track(TrackKind::Subtitle, Some(2));
    let (first, second) = (["First"], ["Second"]);
    let none = Vec::<String>::new();
    assert_eq!(subtitles_at(&mut player, 1.1, &[]), none);
    // Timed for 30 frames a second, played at 23.976: later, and longer.
    let speed = speeds()
        .into_iter()
        .find(|speed| {
            matches!(
                speed,
                Speed::Rates {
                    from: "30",
                    to: "23.976",
                    ..
                }
            )
        })
        .unwrap();
    player.set_subtitle_speed(speed);
    assert_eq!(player.subtitle_speed(), speed);
    assert_eq!(subtitles_at(&mut player, 1.1, &first), first);
    assert_eq!(subtitles_at(&mut player, 1.3, &[]), none);
    assert_eq!(subtitles_at(&mut player, 1.6, &second), second);
    player.set_subtitle_delay(-0.3);
    assert_eq!(subtitles_at(&mut player, 1.3, &second), second);
    // Read whole, they're said to show as they were.
    assert_eq!(player.info().unwrap().subtitle_track, Some(2));

    player.set_subtitle_speed(Speed::AsTimed);
    player.set_subtitle_delay(0.0);
    assert_eq!(subtitles_at(&mut player, 0.5, &first), first);
    assert_eq!(subtitles_at(&mut player, 1.1, &[]), none);
    assert_eq!(subtitles_at(&mut player, 1.5, &second), second);
    assert_eq!(player.info().unwrap().subtitle_track, Some(2));
}

/// Subtitles read whole, as sped ones are, are timed from where the media
/// starts in its file, as those read as it plays are.
#[test]
fn shows_sped_subtitles_from_where_the_media_starts_in_its_file() {
    use super::fitting::{Speed, speeds};
    let clip = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clip-subs.mkv");
    let clip = clip.to_str().expect("a path in UTF-8");
    let later = media(
        "later/clip-subs.mkv",
        &[
            "-i",
            clip,
            "-map",
            "0",
            "-c",
            "copy",
            "-output_ts_offset",
            "10",
        ],
    );
    let mut player = Player::open(Source::File(later), None, options(false, false));
    until(|| {
        player.tick();
        player.frame_pts().is_some()
    });
    // About 10 s in, as each FFmpeg muxes it.
    let start = player.info().unwrap().start;
    assert!((start - 10.0).abs() < 0.1, "{start}");
    player.select_track(TrackKind::Subtitle, Some(2));
    let speed = speeds()
        .into_iter()
        .find(|speed| {
            matches!(
                speed,
                Speed::Rates {
                    from: "24",
                    to: "23.976",
                    ..
                }
            )
        })
        .unwrap();
    player.set_subtitle_speed(speed);
    let (first, second) = (["First"], ["Second"]);
    assert_eq!(subtitles_at(&mut player, 0.5, &first), first);
    assert_eq!(subtitles_at(&mut player, 1.5, &second), second);
}

/// With the window hidden, frames are only consumed a few times a second,
/// and more are due between than the queue holds, so the decoder must skip
/// frames that are already late instead of falling further and further
/// behind. Small frames, so it decodes them faster than they're due,
/// however busy the machine.
#[test]
fn keeps_up_when_frames_are_rarely_consumed() {
    let path = media(
        "small60.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x240:rate=60:duration=6",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
        ],
    );
    let (options, time) = stepped_options(true, false);
    let mut player = Player::open(Source::File(path), None, options);
    until(|| {
        player.tick();
        player.frame_pts().is_some()
    });
    // Each time, 24 frames are due: more than the 16 the queue holds. Its
    // decoder does all it can before each, however long that takes.
    for _ in 0..11 {
        time.step(Duration::from_millis(400));
        player.decoder_looked_again();
        player.tick();
    }
    // Not skipping, 16 of each 24 frames, it'd be a second and a half
    // behind by now.
    let behind = player.position() - player.frame_pts().unwrap();
    assert!(behind < 0.8, "video is {behind:.2}s behind the clock");
}

#[test]
fn decodes_on_the_gpu_when_available() {
    let path = media(
        "video640.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=640x360:rate=30:duration=3",
            "-c:v",
            "libx264",
            "-g",
            "60",
            "-pix_fmt",
            "yuv420p",
        ],
    );
    let mut player = Player::open(
        Source::File(path),
        None,
        PlayerOptions {
            hardware_decoding: true,
            ..options(false, false)
        },
    );
    until(|| {
        player.tick();
        player.frame_pts().is_some()
    });
    let info = player.info().unwrap();
    assert_eq!(info.video_size, Some((640, 360)));
    if cfg!(target_os = "macos") {
        assert_eq!(info.hardware, Some("VideoToolbox"));
    } else {
        eprintln!("hardware decoding: {:?}", info.hardware);
    }
    // Seeking flushes the hardware decoder and still lands on the right frame.
    for target in [1.5, 0.2, 2.9] {
        player.seek(target);
        until(|| {
            player.tick();
            player
                .frame_pts()
                .is_some_and(|pts| (pts - target).abs() < 0.04)
        });
    }
}

/// A video with Dolby Vision's enhancement layer in a track of its own:
/// ten frames of HEVC flagged as profile 7's enhancement layer alone, then
/// the same again as the base layer. With no RPU its layers don't compose,
/// and it plays as its base layer, waiting for the other's frames all the
/// same.
pub(super) fn layered_media() -> PathBuf {
    let plain = media(
        "ten-frames.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=10:duration=1",
            "-c:v",
            "libx265",
            "-x265-params",
            "log-level=error",
            "-pix_fmt",
            "yuv420p10le",
        ],
    );
    made_in(
        &kept(),
        "layered.mp4",
        "ten-frames.mp4 as profile 7's enhancement layer, then as it is",
        |out| with_enhancement_layer(&plain, out).map_err(|err| err.to_string()),
    )
}

/// `from`'s video as an enhancement layer, then as it is, into `to`.
fn with_enhancement_layer(
    from: &std::path::Path,
    to: &std::path::Path,
) -> Result<(), ffmpeg_next::Error> {
    use ffmpeg_next::{codec, ffi, media::Type};

    let mut input = ffmpeg_safe::input_file(from)?;
    let mut output = ffmpeg_next::format::output(to)?;
    let (index, time_base, parameters) = {
        let stream = input.streams().best(Type::Video).unwrap();
        (stream.index(), stream.time_base(), stream.parameters())
    };
    for layer in [true, false] {
        let mut stream = output.add_stream(ffmpeg_next::encoder::find(codec::Id::None))?;
        stream.set_parameters(parameters.clone());
        stream.set_time_base(time_base);
        // SAFETY: the stream's parameters are valid.
        unsafe { (*(*stream.as_mut_ptr()).codecpar).codec_tag = 0 };
        if layer {
            // Profile 7, an RPU and the enhancement layer, no base layer.
            set_dovi_configuration(&mut stream, [1, 0, 7, 6, 1, 1, 0, 6, 0]);
        }
    }
    // MP4 keeps a Dolby Vision configuration only so.
    // SAFETY: setting a field of a valid context.
    unsafe { (*output.as_mut_ptr()).strict_std_compliance = ffi::FF_COMPLIANCE_UNOFFICIAL };
    output.write_header()?;
    let time_bases: Vec<_> = output.streams().map(|s| s.time_base()).collect();
    for (stream, packet) in input.packets() {
        if stream.index() != index {
            continue;
        }
        for (out, &to) in time_bases.iter().enumerate() {
            let mut copy = packet.clone();
            copy.set_stream(out);
            copy.rescale_ts(time_base, to);
            copy.set_position(-1);
            copy.write_interleaved(&mut output)?;
        }
    }
    output.write_trailer()
}

/// Ten frames of 10-bit HEVC tagged PQ and BT.2020, at most 1,000 nits,
/// with no B-frames: as a Dolby Vision base layer is.
pub(super) fn pq_media() -> PathBuf {
    media(
        "ten-frames-pq.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=10:duration=1",
            "-c:v",
            "libx265",
            "-x265-params",
            "log-level=error:bframes=0:max-cll=1000,400:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc",
            "-pix_fmt",
            "yuv420p10le",
        ],
    )
}

/// The same frames negated, losslessly, with their parameter sets in the
/// keyframe: an enhancement layer that looks nothing like its base layer,
/// in more bits.
fn negated_media() -> PathBuf {
    media(
        "ten-frames-negated.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=10:duration=1",
            "-vf",
            "negate",
            "-c:v",
            "libx265",
            "-x265-params",
            "log-level=error:bframes=0:lossless=1:repeat-headers=1",
            "-pix_fmt",
            "yuv420p10le",
        ],
    )
}

/// Where a Dolby Vision profile 7 test file has its enhancement layer.
#[derive(Clone, Copy, Debug)]
pub(super) enum Layout {
    /// In a track of its own, first, in a time base of its own.
    TwoTracks,
    /// In the video's, as Blu-rays have it.
    OneTrack,
    /// Nowhere, though the video's track says it's there.
    Missing,
}

/// `pq_media` as Dolby Vision profile 7's base layer, `negated_media` as
/// its enhancement layer, laid out so, with `enhancement::tests::rpu_nal`'s
/// RPU, mastered at 4,000 nits, with each picture: in the enhancement
/// layer's track, or the video's. Composed, the base layer's luma is a
/// quarter higher, give or take the enhancement layer's sixteenth.
pub(super) fn profile_7_media(layout: Layout) -> PathBuf {
    let (base, layer) = (pq_media(), negated_media());
    // Made again when either is.
    let recipes = [&base, &layer]
        .map(|path| std::fs::read_to_string(path.with_added_extension("made")).unwrap());
    made_in(
        &kept(),
        &format!("profile-7-{layout:?}.mp4"),
        &format!("{recipes:?} as profile 7, {layout:?}, a sixteenth of the layer"),
        |out| profile_7(&base, &layer, layout, out).map_err(|err| err.to_string()),
    )
}

/// Say in `stream`'s parameters that it's Dolby Vision as `record`, the
/// bytes of an `AVDOVIDecoderConfigurationRecord`, says.
pub(super) fn set_dovi_configuration(
    stream: &mut ffmpeg_next::format::stream::StreamMut,
    record: [u8; 9],
) {
    use ffmpeg_next::ffi;

    // SAFETY: the stream's parameters are valid; FFmpeg makes the side
    // data as big as asked, owned by them.
    unsafe {
        let raw = (*stream.as_mut_ptr()).codecpar;
        let side = ffi::av_packet_side_data_new(
            &mut (*raw).coded_side_data,
            &mut (*raw).nb_coded_side_data,
            ffi::AVPacketSideDataType::AV_PKT_DATA_DOVI_CONF,
            record.len(),
            0,
        );
        assert!(!side.is_null());
        std::ptr::copy_nonoverlapping(record.as_ptr(), (*side).data, record.len());
    }
}

/// The packets of the video `path` is, and its parameters and time base.
pub(super) fn video_packets(
    path: &std::path::Path,
) -> Result<
    (
        ffmpeg_next::codec::Parameters,
        Rational,
        Vec<ffmpeg_next::Packet>,
    ),
    ffmpeg_next::Error,
> {
    let mut input = ffmpeg_safe::input_file(path)?;
    let (parameters, time_base) = {
        let stream = input.stream(0).unwrap();
        (stream.parameters(), stream.time_base())
    };
    let packets = input.packets().map(|(_, packet)| packet).collect();
    Ok((parameters, time_base, packets))
}

/// The NAL units of an MP4 packet, each after its 4-byte length.
fn nal_units(mut data: &[u8]) -> Vec<&[u8]> {
    let mut units = Vec::new();
    while let Some((length, rest)) = data.split_first_chunk::<4>() {
        let (unit, after) = rest.split_at(u32::from_be_bytes(*length) as usize);
        units.push(unit);
        data = after;
    }
    units
}

/// `packet` with `units` after its own NAL units, as it was otherwise.
pub(super) fn appended(packet: &ffmpeg_next::Packet, units: &[Vec<u8>]) -> ffmpeg_next::Packet {
    let mut data = packet.data().unwrap().to_vec();
    for unit in units {
        data.extend(u32::try_from(unit.len()).unwrap().to_be_bytes());
        data.extend(unit);
    }
    let mut with = ffmpeg_next::Packet::copy(&data);
    with.set_pts(packet.pts());
    with.set_dts(packet.dts());
    with.set_duration(packet.duration());
    with.set_flags(packet.flags());
    with
}

/// `base` and `layer`'s videos as Dolby Vision profile 7's two layers, laid
/// out so, into `to`.
fn profile_7(
    base: &std::path::Path,
    layer: &std::path::Path,
    layout: Layout,
    to: &std::path::Path,
) -> Result<(), ffmpeg_next::Error> {
    use ffmpeg_next::{codec, ffi};

    let (base_parameters, base_time_base, base_packets) = video_packets(base)?;
    let (layer_parameters, layer_time_base, layer_packets) = video_packets(layer)?;
    assert_eq!(base_packets.len(), layer_packets.len());
    let rpu = super::enhancement::tests::rpu_nal(3696);
    // Profile 7, an RPU, and the layers each track has.
    let record = |enhancement: u8, base: u8| [1u8, 0, 7, 6, 1, enhancement, base, 6, 0];
    let tracks = match layout {
        Layout::TwoTracks => vec![
            (
                &layer_parameters,
                Rational::new(1, 90_000),
                Some(record(1, 0)),
            ),
            (&base_parameters, base_time_base, None),
        ],
        Layout::OneTrack | Layout::Missing => {
            vec![(&base_parameters, base_time_base, Some(record(1, 1)))]
        }
    };
    let mut output = ffmpeg_next::format::output(to)?;
    for (parameters, time_base, record) in tracks {
        let mut stream = output.add_stream(ffmpeg_next::encoder::find(codec::Id::None))?;
        stream.set_parameters(parameters.clone());
        stream.set_time_base(time_base);
        // SAFETY: the stream's parameters are valid.
        unsafe { (*(*stream.as_mut_ptr()).codecpar).codec_tag = 0 };
        if let Some(record) = record {
            set_dovi_configuration(&mut stream, record);
        }
    }
    // MP4 keeps a Dolby Vision configuration only so.
    // SAFETY: setting a field of a valid context.
    unsafe { (*output.as_mut_ptr()).strict_std_compliance = ffi::FF_COMPLIANCE_UNOFFICIAL };
    output.write_header()?;
    let time_bases: Vec<_> = output.streams().map(|s| s.time_base()).collect();
    for (base, layer) in base_packets.iter().zip(&layer_packets) {
        let written = match layout {
            Layout::TwoTracks => vec![
                (appended(layer, std::slice::from_ref(&rpu)), layer_time_base),
                (base.clone(), base_time_base),
            ],
            Layout::OneTrack | Layout::Missing => {
                // The enhancement layer's units, each in one of type 63.
                let mut units: Vec<Vec<u8>> = match layout {
                    Layout::OneTrack => nal_units(layer.data().unwrap())
                        .into_iter()
                        .map(|unit| [&[63 << 1, 1], unit].concat())
                        .collect(),
                    _ => Vec::new(),
                };
                units.push(rpu.clone());
                vec![(appended(base, &units), base_time_base)]
            }
        };
        for (index, (mut packet, from)) in written.into_iter().enumerate() {
            packet.set_stream(index);
            packet.rescale_ts(from, time_bases[index]);
            packet.set_position(-1);
            packet.write_interleaved(&mut output)?;
        }
    }
    output.write_trailer()
}

/// Its enhancement layer, in a track of its own, isn't a track to pick,
/// and doesn't hold up its base layer, which plays, seeks and is
/// screenshot as any video.
#[test]
fn plays_a_dolby_vision_enhancement_layer_with_its_base_layer() {
    use super::tracks::Track;

    let path = layered_media();
    let input = ffmpeg_safe::input_file(&path).unwrap();
    let tracks: Vec<_> = input.streams().filter_map(|s| Track::of(&s)).collect();
    assert_eq!(tracks.iter().map(|t| t.index).collect::<Vec<_>>(), [1]);
    drop(input);

    let (options, time) = stepped_options(true, false);
    let mut player = Player::open(Source::File(path.clone()), None, options);
    let shown = each_frame_shown(&mut player, &time, 10, |_, _| {});
    assert_eq!(shown.len(), 10, "{shown:?}");
    let info = player.info().unwrap();
    assert_eq!(info.tracks(TrackKind::Video).count(), 1);
    player.seek(0.5);
    until(|| {
        player.tick();
        player
            .frame_pts()
            .is_some_and(|pts| (0.5..0.6).contains(&pts))
    });
    player.scrub(0.35);
    until(|| {
        player.tick();
        player
            .frame_pts()
            .is_some_and(|pts| (0.3..0.4).contains(&pts))
    });
    let still = super::still::grab(&Source::File(path), None, 1, 5, false).unwrap();
    assert_eq!((still.width, still.height), (320, 180));
}

/// How green `still` is on average, 0 to 1: what composing the profile 7
/// test files raises, kept HDR.
pub(super) fn green(still: &super::still::Still) -> f64 {
    let sum: f64 = still.pixels.iter().map(|pixel| f64::from(pixel[1])).sum();
    sum / still.pixels.len() as f64 / 65535.0
}

/// How far apart two stills of a size are on average, 0 to 1.
fn apart(a: &super::still::Still, b: &super::still::Still) -> f64 {
    assert_eq!((a.width, a.height), (b.width, b.height));
    let sum: f64 = a
        .pixels
        .iter()
        .zip(&b.pixels)
        .flat_map(|(a, b)| (0..3).map(|c| f64::from(a[c].abs_diff(b[c]))))
        .sum();
    sum / (a.pixels.len() * 3) as f64 / 65535.0
}

/// How green the base layer of the profile 7 test files is, plain, in its
/// first frame.
pub(super) fn plain_green() -> f64 {
    green(&super::still::grab(&Source::File(pq_media()), None, 0, 0, true).unwrap())
}

/// Dolby Vision profile 7, its enhancement layer in a track of its own or
/// in the video's, shows each frame composed, decoded in software or on the
/// GPU, as its screenshot (composed apart) shows it: as it plays, after a
/// seek and as it's scrubbed. Its enhancement layer is no track to pick,
/// nor the video shown, though FFmpeg would take a track of its own for the
/// best.
#[test]
fn plays_dolby_vision_profile_7_composed() {
    use super::tracks::Track;

    let plain = plain_green();
    for (layout, video) in [(Layout::TwoTracks, 1), (Layout::OneTrack, 0)] {
        let path = profile_7_media(layout);
        let input = ffmpeg_safe::input_file(&path).unwrap();
        let tracks: Vec<_> = input
            .streams()
            .filter_map(|s| Track::of(&s))
            .map(|t| t.index)
            .collect();
        assert_eq!(tracks, [video], "{layout:?}");
        let time_base = f64::from(input.stream(video).unwrap().time_base());
        drop(input);
        let composed = |player: &Player| {
            let shown = super::still::shown(&player.frame().unwrap(), true).unwrap();
            let timestamp = (player.frame_pts().unwrap() / time_base).round() as i64;
            let source = Source::File(path.clone());
            let screenshot = super::still::grab(&source, None, video, timestamp, true).unwrap();
            green(&shown) - plain > 0.1 && apart(&shown, &screenshot) < 0.002
        };
        for hardware in [false, true] {
            let what = format!("{layout:?}, hardware decoding {hardware}");
            let (options, time) = stepped_options(true, false);
            let mut player = Player::open(
                Source::File(path.clone()),
                None,
                PlayerOptions {
                    hardware_decoding: hardware,
                    ..options
                },
            );
            let shown = each_frame_shown(&mut player, &time, 10, |player, pts| {
                assert!(composed(player), "{what}: the frame at {pts}");
            });
            assert_eq!(shown.len(), 10, "{what}: {shown:?}");
            #[cfg(target_os = "macos")]
            macos::keeps_the_masters_peak(&player, &what);
            player.seek(0.5);
            until(|| {
                player.tick();
                player
                    .frame_pts()
                    .is_some_and(|pts| (0.5..0.6).contains(&pts))
            });
            assert!(composed(&player), "{what}: after a seek");
            player.scrub(0.35);
            until(|| {
                player.tick();
                player
                    .frame_pts()
                    .is_some_and(|pts| (0.3..0.4).contains(&pts))
            });
            assert!(composed(&player), "{what}: as it's scrubbed");
        }
    }
}

/// A video that says it has Dolby Vision profile 7's enhancement layer and
/// hasn't plays as its base layer: every frame, the one a seek is to, and
/// the one a scrub is to.
#[test]
fn plays_a_base_layer_whose_enhancement_layer_is_missing() {
    let plain = plain_green();
    let path = profile_7_media(Layout::Missing);
    let (options, time) = stepped_options(true, false);
    let mut player = Player::open(Source::File(path), None, options);
    let as_it_is = |player: &Player| {
        let still = super::still::shown(&player.frame().unwrap(), true).unwrap();
        (green(&still) - plain).abs() < 0.05
    };
    let shown = each_frame_shown(&mut player, &time, 10, |player, pts| {
        assert!(as_it_is(player), "the frame at {pts}");
    });
    assert_eq!(shown.len(), 10, "{shown:?}");
    player.seek(0.5);
    until(|| {
        player.tick();
        player
            .frame_pts()
            .is_some_and(|pts| (0.5..0.6).contains(&pts))
    });
    player.scrub(0.35);
    until(|| {
        player.tick();
        player
            .frame_pts()
            .is_some_and(|pts| (0.3..0.4).contains(&pts))
    });
    assert!(as_it_is(&player));
}

// ---------------------------------------------------------------------------
// Network streams, served from a tiny HTTP server on localhost.

pub(crate) mod http {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{SocketAddr, TcpListener, TcpStream};
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use crate::media::clock::Time;
    use crate::testing::Gate;

    /// The paths asked for, in order.
    pub type Asked = Arc<Mutex<Vec<String>>>;

    /// How each response pauses halfway through, like a congested
    /// connection's, its ranges not offered: till its client goes, or till
    /// the test opens a gate.
    #[derive(Clone)]
    enum Stall {
        TillGone,
        Till(Arc<Gate>),
    }

    /// Serve files from `dir`, with byte ranges like a real web server.
    /// With `stall`, ranges aren't offered and each response stops halfway
    /// through, like a congested connection: for longer than any test
    /// waits, till its client goes, however long `stall` says.
    pub fn serve(dir: PathBuf, stall: Option<Duration>) -> SocketAddr {
        serve_noting(dir, stall).0
    }

    /// As `serve`, noting each path asked for.
    pub fn serve_noting(dir: PathBuf, stall: Option<Duration>) -> (SocketAddr, Asked) {
        let (addr, asked, _) = serve_all(dir, stall.map(|_| Stall::TillGone));
        (addr, asked)
    }

    /// As `serve`, each response paused halfway through till the gate it
    /// gives is opened.
    pub fn serve_stalling(dir: PathBuf) -> (SocketAddr, Arc<Gate>) {
        let gate = Arc::new(Gate::default());
        let (addr, _, _) = serve_all(dir, Some(Stall::Till(gate.clone())));
        (addr, gate)
    }

    /// As `serve`, holding a request unanswered when told to (`Hold`).
    pub fn serve_holding(dir: PathBuf) -> (SocketAddr, Arc<Hold>) {
        let (addr, _, hold) = serve_all(dir, None);
        (addr, hold)
    }

    fn serve_all(dir: PathBuf, stall: Option<Stall>) -> (SocketAddr, Asked, Arc<Hold>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (asked, hold) = (Asked::default(), Arc::new(Hold::default()));
        let (noting, holding) = (asked.clone(), hold.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let dir = dir.clone();
                let (noting, holding) = (noting.clone(), holding.clone());
                let stall = stall.clone();
                std::thread::spawn(move || respond(stream, &dir, stall, &noting, &holding));
            }
        });
        (addr, asked, hold)
    }

    /// A request to hold unanswered till its client goes, as a server
    /// that's stopped answering does: the next for a path, once told.
    #[derive(Default)]
    pub struct Hold {
        /// The path the next request for is held, and whether one is.
        state: Mutex<(Option<String>, bool)>,
        changed: std::sync::Condvar,
    }

    impl Hold {
        /// Hold the next request for `path`.
        pub fn next(&self, path: &str) {
            *self.state.lock().unwrap() = (Some(path.to_owned()), false);
        }

        /// Whether one is held, waiting `within` for one to be.
        pub fn held(&self, within: Duration) -> bool {
            let state = self.state.lock().unwrap();
            let (state, _) = self
                .changed
                .wait_timeout_while(state, within, |(_, held)| !*held)
                .unwrap();
            state.1
        }

        /// Whether a request for `path` is to be held: once. A test
        /// waiting for it to be (`testing::until`) looks again then.
        fn holds(&self, path: &str) -> bool {
            let mut state = self.state.lock().unwrap();
            if state.0.as_deref() != Some(path) {
                return false;
            }
            *state = (None, true);
            self.changed.notify_all();
            crate::testing::changed();
            true
        }
    }

    /// Serve `file`, at any path, as a live stream's server does: with no
    /// length, as fast as it plays over `seconds` of the system's time,
    /// then nothing more till the client goes.
    pub fn serve_live(file: PathBuf, seconds: f64) -> SocketAddr {
        serve_live_on(file, seconds, Time::System)
    }

    /// As `serve_live`, over `seconds` of `time`: one a test steps, as the
    /// test steps it.
    pub fn serve_live_on(file: PathBuf, seconds: f64, time: Time) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (file, time) = (file.clone(), time.clone());
                std::thread::spawn(move || stream_live(stream, &file, seconds, &time));
            }
        });
        addr
    }

    fn stream_live(mut stream: TcpStream, file: &Path, seconds: f64, time: &Time) {
        const CHUNKS: usize = 100;
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        while reader.read_line(&mut line).is_ok_and(|n| n > 2) {
            line.clear();
        }
        let body = std::fs::read(file).unwrap();
        let header = b"HTTP/1.1 200 OK\r\nContent-Type: video/mp2t\r\nConnection: close\r\n\r\n";
        let _ = stream.write_all(header);
        let pause = Duration::from_secs_f64(seconds / CHUNKS as f64);
        let mut due = time.now();
        for chunk in body.chunks(body.len().div_ceil(CHUNKS)) {
            if stream.write_all(chunk).is_err() {
                return;
            }
            due += pause;
            time.sleep_until(due);
        }
        let _ = reader.read(&mut [0; 1]);
    }

    fn respond(
        mut stream: TcpStream,
        dir: &Path,
        stall: Option<Stall>,
        asked: &Asked,
        hold: &Hold,
    ) {
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut request = String::new();
        if reader.read_line(&mut request).is_err() {
            return;
        }
        let mut start = 0;
        let mut line = String::new();
        while reader.read_line(&mut line).is_ok_and(|n| n > 2) {
            if let Some(range) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                start = range
                    .split('-')
                    .next()
                    .and_then(|n| n.trim().parse().ok())
                    .unwrap_or(0);
            }
            line.clear();
        }
        let path = request.split_whitespace().nth(1).unwrap_or("/");
        asked.lock().unwrap().push(path.to_owned());
        // A test waiting for it to be asked for looks again.
        crate::testing::changed();
        if hold.holds(path) {
            // Till the client goes.
            let _ = reader.read(&mut [0; 1]);
            return;
        }
        let Ok(body) = std::fs::read(dir.join(path.trim_start_matches('/'))) else {
            let _ = stream.write_all(
                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            );
            return;
        };
        let len = body.len();
        let header = if stall.is_some() {
            format!("HTTP/1.1 200 OK\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n")
        } else if start > 0 {
            if start >= len {
                let _ = stream.write_all(format!("HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{len}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes());
                return;
            }
            format!(
                "HTTP/1.1 206 Partial Content\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{}/{len}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                len - 1,
                len - start
            )
        } else {
            format!(
                "HTTP/1.1 200 OK\r\nAccept-Ranges: bytes\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n"
            )
        };
        let body = if stall.is_some() {
            &body[..]
        } else {
            &body[start..]
        };
        let _ = stream.write_all(header.as_bytes());
        let (first, rest) = body.split_at(if stall.is_some() {
            body.len() / 2
        } else {
            body.len()
        });
        let _ = stream.write_all(first);
        if let Some(stall) = stall {
            let _ = stream.flush();
            let address = stream.local_addr().map(|address| address.to_string());
            let _holding = address.map(crate::testing::HoldingBack::new);
            match stall {
                Stall::TillGone => {
                    let _ = reader.read(&mut [0; 1]);
                    return;
                }
                Stall::Till(gate) => gate.pass(),
            }
        }
        let _ = stream.write_all(rest);
    }
}

/// How `stream_media` makes its video.
const STREAM: &[&str] = &[
    "-f",
    "lavfi",
    "-i",
    "testsrc=size=320x240:rate=25:duration=4",
    "-f",
    "lavfi",
    "-i",
    "sine=frequency=440:sample_rate=48000:duration=4",
    "-c:v",
    "libx264",
    "-preset",
    "ultrafast",
    "-g",
    "25",
    "-pix_fmt",
    "yuv420p",
    "-c:a",
    "aac",
    "-ac",
    "2",
];

/// How `stream_media` makes the HLS version of its video.
const HLS: &[&str] = &[
    "-c",
    "copy",
    "-f",
    "hls",
    "-hls_time",
    "1",
    "-hls_list_size",
    "0",
    "-hls_playlist_type",
    "vod",
];

/// A short video with sound, as MPEG-TS, plus an HLS version of it in `hls/`.
pub(crate) fn stream_media() -> PathBuf {
    let ts = media("stream.ts", STREAM);
    let dir = ts.parent().unwrap().to_path_buf();
    made_in(&dir, "hls", &format!("{STREAM:?} {HLS:?}"), |hls| {
        std::fs::create_dir(hls).map_err(|err| err.to_string())?;
        let status = crate::testing::ffmpeg()
            .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
            .arg(&ts)
            .args(HLS)
            .arg("-hls_segment_filename")
            .arg(hls.join("segment%d.ts"))
            .arg(hls.join("vod.m3u8"))
            .status()
            .map_err(|err| err.to_string())?;
        if !status.success() {
            return Err("ffmpeg couldn't make the HLS version".into());
        }
        // The same segments without an end: what a live stream looks like.
        let vod = std::fs::read_to_string(hls.join("vod.m3u8")).map_err(|err| err.to_string())?;
        let live: String = vod
            .lines()
            .filter(|l| !l.starts_with("#EXT-X-ENDLIST") && !l.starts_with("#EXT-X-PLAYLIST-TYPE"))
            .map(|l| format!("{l}\n"))
            .collect();
        std::fs::write(hls.join("live.m3u8"), live).map_err(|err| err.to_string())
    });
    dir
}

#[test]
fn plays_a_file_over_http() {
    let dir = stream_media();
    let addr = http::serve(dir, None);
    let mixer = Mixer::patient(48_000);
    let (options, time) = stepped_options(true, false);
    let source = Source::parse_url(&format!("http://{addr}/stream.ts")).unwrap();
    let mut player = Player::open(source, Some(mixer.clone()), options);
    let heard = drain_audio(&mut player, &time, &mixer, |_| false);
    assert!(player.error().is_none(), "{:?}", player.error());
    let info = player.info().unwrap();
    assert!(info.has_video && info.has_audio && !info.live, "{info:?}");
    assert!((info.duration.unwrap() - 4.0).abs() < 0.2, "{info:?}");
    assert!(player.frame_pts().is_some());
    assert!(!player.is_playing(), "the stream should have ended");
    // Four seconds of audio (AAC priming may trim a frame).
    assert!(
        (heard as i64 - 4 * 48_000).abs() < 4_800,
        "heard {heard} frames"
    );
}

#[test]
fn plays_and_seeks_hls() {
    let dir = stream_media();
    let addr = http::serve(dir, None);
    let source = Source::parse_url(&format!("http://{addr}/hls/vod.m3u8")).unwrap();
    let mut player = Player::open(source, None, options(false, false));
    until(|| {
        player.tick();
        player.frame_pts().is_some()
    });
    let info = player.info().unwrap();
    assert!(!info.live);
    assert!((info.duration.unwrap() - 4.0).abs() < 0.2, "{info:?}");
    player.seek(2.5);
    until(|| {
        player.tick();
        player
            .frame_pts()
            .is_some_and(|pts| (pts - 2.5).abs() < 0.045)
    });
}

#[test]
fn treats_playlists_without_an_end_as_live() {
    let dir = stream_media();
    let addr = http::serve(dir, None);
    let source = Source::parse_url(&format!("http://{addr}/hls/live.m3u8")).unwrap();
    let mut player = Player::open(source, None, options(true, false));
    until(|| {
        player.tick();
        player.frame_pts().is_some()
    });
    assert!(player.is_live());
    assert_eq!(player.duration(), None);
    // Past the live edge, it stays live.
    let before = player.position();
    player.seek(before + 30.0);
    assert!(player.position() < before + 1.0);
}

/// A live playlist whose last segment lasts an hour, so it's loaded again
/// an hour after it was. Two empty segments end it. The first may be asked
/// for as the one before it opens, to have it ready; the second only once
/// all before it has been read, and nothing more is read till the playlist
/// is.
const LIVE_FOR_AN_HOUR: &str = "#EXTM3U
#EXT-X-TARGETDURATION:3600
#EXT-X-MEDIA-SEQUENCE:0
#EXTINF:4,
stream.ts
#EXTINF:1,
empty.ts
#EXTINF:3600,
last.ts
";

/// Closing a live stream doesn't wait for its playlist to be loaded again.
/// If it did, this would hang for an hour.
#[test]
fn closing_a_live_stream_doesnt_wait_for_its_playlist() {
    let stream = in_own_folder(
        &stream_media().join("stream.ts"),
        "closing_a_live_stream_doesnt_wait_for_its_playlist",
        &[
            ("live.m3u8", LIVE_FOR_AN_HOUR),
            ("empty.ts", ""),
            ("last.ts", ""),
        ],
    );
    let (addr, asked) = http::serve_noting(stream.parent().unwrap().to_owned(), None);
    let source = Source::parse_url(&format!("http://{addr}/live.m3u8")).unwrap();
    let mut player = Player::open(source, None, options(true, false));
    until(|| {
        player.tick();
        player.frame_pts().is_some()
    });
    assert!(player.is_live());
    // All of it read, it waits for the playlist.
    until(|| asked.lock().unwrap().iter().any(|path| path == "/last.ts"));
    // Each of its threads holds what it shares with them, and with that
    // the frames it keeps, which go once the last of them has ended.
    let kept = Arc::downgrade(player.shared().cache());
    drop(player);
    until(|| kept.strong_count() == 0);
}

#[test]
fn waits_for_a_stalled_stream_and_resumes() {
    let dir = stream_media();
    let (addr, gate) = http::serve_stalling(dir);
    let mixer = Mixer::patient(48_000);
    let (options, time) = stepped_options(true, false);
    let url = format!("http://{addr}/stream.ts");
    let source = Source::parse_url(&url).unwrap();
    let mut player = Player::open(source, Some(mixer.clone()), options);
    let rate = f64::from(mixer.sample_rate());
    let queued = |player: &Player| (player.shared().queued_audio() * rate).ceil() as usize;
    // What it has of the half the server sent, a buffer at a time, each
    // at the time it's heard, till it runs dry.
    let mut heard = 0;
    let mut buffer = vec![0.0; 512 * SOURCE_CHANNELS];
    loop {
        until(|| {
            player.tick();
            player.error().is_some()
                || !player.is_playing()
                || if player.is_buffering() {
                    heard > 0
                } else {
                    queued(&player) >= 512 || crate::testing::holds_back(&url)
                }
        });
        if player.error().is_some() || !player.is_playing() || player.is_buffering() {
            break;
        }
        if queued(&player) < 512 {
            // Short of a buffer, the rest held back: what came may end
            // there, once its decoder has looked at all it was given. Any
            // still to come of it is heard once it's run dry, the stall
            // then a little sooner.
            player.decoder_looked_again();
        }
        let frames = queued(&player).min(512);
        let mix = &mut buffer[..frames * SOURCE_CHANNELS];
        mix.fill(0.0);
        mixer.mix(mix, 0.0, time.now());
        heard += mix
            .as_chunks::<2>()
            .0
            .iter()
            .filter(|f| f[0].abs() > 1e-6)
            .count();
        time.step(Duration::from_secs_f64(frames as f64 / rate));
    }
    assert!(player.error().is_none(), "{:?}", player.error());
    assert!(player.is_buffering(), "the player never noticed the stall");
    // Three seconds go by with nothing more come: it waits, its clock held.
    let at = player.position();
    time.step(Duration::from_secs(3));
    player.tick();
    assert!(player.is_buffering());
    assert_eq!(player.position(), at, "its clock held");
    gate.open();
    let [rest, _] = drain_each_side(&mut player, &time, &mixer, |_, _| false);
    let heard = heard + rest;
    assert!(!player.is_playing(), "the stream should have ended");
    // Everything was heard despite the pause in the middle: the player held
    // the clock instead of skipping ahead.
    assert!(
        (heard as i64 - 4 * 48_000).abs() < 4_800,
        "heard {heard} frames"
    );
}

#[test]
fn reports_unreachable_streams() {
    ffmpeg_next::init().unwrap();
    // Nothing listens on port 9 (discard) on test machines.
    let source = Source::parse_url("http://127.0.0.1:9/missing.ts").unwrap();
    let mut player = Player::open(source, None, options(true, false));
    until(|| {
        player.tick();
        player.error().is_some()
    });
    let error = player.error().unwrap();
    assert!(
        error.contains("could not open http://127.0.0.1:9/missing.ts"),
        "{error}"
    );
}

/// A server that accepts the connection and then never answers. Closing the
/// player must abort the blocked read instead of leaving threads behind.
#[test]
fn closing_aborts_a_hanging_connection() {
    use std::io::Read;
    use std::net::TcpListener;

    ffmpeg_next::init().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let source = Source::parse_url(&format!("http://{addr}/hang.ts")).unwrap();
    let player = Player::open(source, None, options(true, false));
    let (mut connection, _) = listener.accept().unwrap();
    // Read the request; FFmpeg now waits for a response that never comes.
    let mut request = [0u8; 4096];
    assert!(connection.read(&mut request).unwrap() > 0);

    let given_up = player.shared().stops_interrupting();
    drop(player);
    // The connection is closed (read returns 0) once FFmpeg gives up.
    let closed = loop {
        match connection.read(&mut request) {
            Ok(0) => break true,
            Ok(_) => continue,
            Err(_) => break false,
        }
    };
    assert!(closed, "the connection was left open");
    // It gave up as it was told to. Its reads also time out, after 15
    // seconds of nothing, and that would close it too.
    assert!(given_up() >= 1, "the read wasn't told to give up");
}

/// Screenshots decode the frame shown again, at full size whatever the
/// resolution limit, and find exactly that frame though it isn't a keyframe.
#[test]
fn stills_are_the_frame_shown_at_full_size() {
    use super::still;

    // Each frame a flat grey a few levels brighter than the one before.
    let path = media(
        "frames.mkv",
        &[
            "-f",
            "lavfi",
            "-i",
            "color=black:size=640x360:rate=25:duration=2,format=yuv420p,\
             geq=lum='16+4*N':cb=128:cr=128",
            "-c:v",
            "libx264",
            "-g",
            "50",
            "-crf",
            "1",
            "-pix_fmt",
            "yuv420p",
        ],
    );
    let source = Source::File(path);
    let mut player = Player::open(
        source.clone(),
        None,
        PlayerOptions {
            max_short_side: Some(180),
            ..options(false, false)
        },
    );
    until(|| {
        player.tick();
        player.frame_pts().is_some()
    });
    player.seek(1.0);
    until(|| {
        player.tick();
        player
            .frame_pts()
            .is_some_and(|pts| (pts - 1.0).abs() < 0.01)
    });
    assert_eq!(player.frame().unwrap().size(), (320, 180));
    let stream = player.info().unwrap().video_track.unwrap();
    let timestamp = player.frame_timestamp().unwrap();

    let grey = |still: &still::Still| f64::from(still.pixels[still.pixels.len() / 2][1]) / 257.0;
    // Frame `n` in full-range RGB.
    let frame = |n: f64| 4.0 * n * 255.0 / 219.0;
    let shot = still::grab(&source, None, stream, timestamp, false).unwrap();
    assert_eq!((shot.width, shot.height, shot.hdr), (640, 360, None));
    assert!((grey(&shot) - frame(25.0)).abs() < 1.5, "{}", grey(&shot));
    // The first frame, which is a keyframe, too.
    let first = still::grab(&source, None, stream, 0, false).unwrap();
    assert!(grey(&first) < 1.5, "{}", grey(&first));
}

/// HDR stills either look as an SDR screen shows them or keep their PQ
/// signal, which tone maps to the same picture.
#[test]
fn hdr_stills_keep_their_signal() {
    use super::hdr::{REFERENCE_WHITE_NITS, ToneMapper, Transfer, pq_to_nits};
    use super::still;

    let path = media(
        "still-pq.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=25:duration=1",
            "-c:v",
            "libx265",
            "-crf",
            "8",
            "-pix_fmt",
            "yuv420p10le",
            "-color_primaries",
            "bt2020",
            "-color_trc",
            "smpte2084",
            "-colorspace",
            "bt2020nc",
            "-x265-params",
            "log-level=error:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc",
        ],
    );
    let source = Source::File(path);
    let sdr = still::grab(&source, None, 0, 0, false).unwrap();
    let hdr = still::grab(&source, None, 0, 0, true).unwrap();
    assert_eq!(sdr.hdr, None);
    assert_eq!(hdr.hdr, Some(Transfer::Pq));
    assert_eq!((hdr.width, hdr.height), (sdr.width, sdr.height));
    let mut mapper = ToneMapper::new(Transfer::Pq);
    mapper.set_tone_curve(crate::media::picture::tone_mapping().curve);
    let mut worst = 0;
    for (kept, shown) in hdr.pixels.iter().zip(&sdr.pixels).step_by(97) {
        let light = kept.map(|s| pq_to_nits(f32::from(s) / 65535.0) / REFERENCE_WHITE_NITS);
        let [b, g, r, _] = mapper.output(light);
        for (mapped, shown) in [r, g, b].into_iter().zip(shown) {
            worst = worst.max((i32::from(mapped) - i32::from(shown / 257)).abs());
        }
    }
    assert!(worst <= 3, "kept HDR tone maps {worst} levels off");
}
