use super::*;

const RATE: u32 = 48_000;

/// `seconds` of a sine at `hz`, the same in both channels, interleaved.
pub(super) fn tone(hz: f64, seconds: f64) -> Vec<f32> {
    let frames = (seconds * f64::from(RATE)) as usize;
    (0..frames)
        .flat_map(|i| {
            let x = (std::f64::consts::TAU * hz * i as f64 / f64::from(RATE)).sin() as f32;
            [x, x]
        })
        .collect()
}

/// What `stretch` makes of `sound`, from time 0, at `speed`, fed as it
/// wants; and the time it says is heard before each half window.
pub(super) fn play(stretch: &mut Stretch, sound: &[f32], speed: f64) -> (Vec<f32>, Vec<f64>) {
    let mut fed = 0;
    let mut heard = Vec::new();
    let mut times = Vec::new();
    loop {
        let pts = fed as f64 / f64::from(RATE);
        fed += stretch.feed(pts, &sound[fed * SOURCE_CHANNELS..]);
        if !stretch.step(speed) {
            assert!(stretch.wants() > 0, "it steps once fed what it wants");
            if fed * SOURCE_CHANNELS == sound.len() {
                return (heard, times);
            }
            continue;
        }
        times.push(stretch.read_pts().unwrap());
        let ready = stretch.ready().len() / SOURCE_CHANNELS;
        heard.extend_from_slice(stretch.ready());
        stretch.take(ready);
    }
}

/// How many times a second `sound`'s left channel crosses zero going up.
fn pitch(sound: &[f32]) -> f64 {
    let left: Vec<f32> = sound.iter().step_by(SOURCE_CHANNELS).copied().collect();
    let ups = left
        .windows(2)
        .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
        .count();
    ups as f64 * f64::from(RATE) / left.len() as f64
}

#[test]
fn faster_or_slower_it_takes_less_or_more_time_at_the_same_pitch() {
    let sound = tone(440.0, 4.0);
    for speed in [0.25, 0.5, 0.8, 1.25, 1.5, 2.0, 3.0, 4.0] {
        let (heard, _) = play(&mut Stretch::new(RATE), &sound, speed);
        let seconds = heard.len() as f64 / SOURCE_CHANNELS as f64 / f64::from(RATE);
        // All but the last window or so, which waits for more.
        let expected = 4.0 / speed;
        assert!(
            (seconds - expected).abs() < 0.06 + 0.06 / speed,
            "at {speed}: {seconds} s, not {expected}"
        );
        let hz = pitch(&heard);
        assert!((hz - 440.0).abs() < 4.0, "at {speed}: {hz} Hz");
    }
}

#[test]
fn at_its_own_speed_it_s_heard_as_it_is_from_the_first_frame() {
    let sound = tone(1000.0, 0.5);
    let mut stretch = Stretch::new(RATE);
    let (heard, _) = play(&mut stretch, &sound, 1.0);
    let hop = stretch.hop * SOURCE_CHANNELS;
    assert!(heard.len() > hop * 10);
    for (at, (x, y)) in heard.iter().zip(&sound).enumerate() {
        assert!((x - y).abs() < 1e-5, "at {at}: {x} for {y}");
    }
}

#[test]
fn faster_or_slower_its_first_half_window_is_heard_as_it_is_not_faded_in() {
    let sound = tone(1000.0, 0.5);
    for speed in [0.5, 2.0, 4.0] {
        let mut stretch = Stretch::new(RATE);
        let (heard, _) = play(&mut stretch, &sound, speed);
        let hop = stretch.hop * SOURCE_CHANNELS;
        for (at, (x, y)) in heard.iter().zip(&sound).take(hop).enumerate() {
            assert!((x - y).abs() < 1e-5, "at {speed}, at {at}: {x} for {y}");
        }
    }
}

/// Each place a window may go on from is compared once with the sound
/// before it, roughly and then around the best of those.
#[test]
fn a_place_is_compared_once() {
    let mut stretch = Stretch::new(RATE);
    stretch.feed(0.0, &tone(440.0, 0.5));
    COMPARED.set(0);
    let nominal = stretch.search * 2;
    stretch.best(0, nominal);
    let roughly = (2 * stretch.search + 1).div_ceil(ROUGH);
    let around = 2 * ROUGH - 1;
    let compared = COMPARED.get();
    assert!(
        (roughly..=roughly + around).contains(&compared),
        "{compared}"
    );
}

#[test]
fn reset_its_first_half_window_is_heard_as_it_is_again() {
    let sound = tone(700.0, 0.5);
    let mut stretch = Stretch::new(RATE);
    play(&mut stretch, &sound[..sound.len() / 2], 2.0);
    stretch.reset();
    let (heard, _) = play(&mut stretch, &sound, 2.0);
    let hop = stretch.hop * SOURCE_CHANNELS;
    for (at, (x, y)) in heard.iter().zip(&sound).take(hop).enumerate() {
        assert!((x - y).abs() < 1e-5, "at {at}: {x} for {y}");
    }
}

#[test]
fn what_s_heard_moves_at_its_speed() {
    let sound = tone(300.0, 3.0);
    for speed in [0.5, 1.0, 2.0] {
        let mut stretch = Stretch::new(RATE);
        let (_, times) = play(&mut stretch, &sound, speed);
        let step = stretch.hop as f64 / f64::from(RATE) * speed;
        assert_eq!(times[0], 0.0);
        for pair in times.windows(2) {
            assert!(
                (pair[1] - pair[0] - step).abs() < 1e-9,
                "at {speed}: {pair:?}"
            );
        }
    }
}

#[test]
fn its_speed_can_change_as_it_plays() {
    let sound = tone(440.0, 2.0);
    let mut stretch = Stretch::new(RATE);
    let half = sound.len() / 2;
    let (first, _) = play(&mut stretch, &sound[..half], 2.0);
    let before = stretch.read_pts().unwrap();
    let (second, times) = play(&mut stretch, &sound[half..], 0.5);
    assert!(times[0] >= before, "{} then {before}", times[0]);
    assert!((pitch(&first) - 440.0).abs() < 4.0);
    assert!((pitch(&second) - 440.0).abs() < 4.0);
}

#[test]
fn reset_it_holds_nothing_and_takes_its_time_afresh() {
    let sound = tone(440.0, 0.5);
    let mut stretch = Stretch::new(RATE);
    play(&mut stretch, &sound, 1.5);
    assert!(stretch.is_active());
    stretch.reset();
    assert!(!stretch.is_active());
    assert_eq!(stretch.read_pts(), None);
    assert!(stretch.ready().is_empty());
    let wanted = stretch.wants();
    assert_eq!(stretch.feed(10.0, &sound), wanted, "only what it wants");
    assert_eq!(stretch.read_pts(), Some(10.0));
}

#[test]
fn it_steps_only_once_what_s_ready_is_heard() {
    let sound = tone(440.0, 0.5);
    let mut stretch = Stretch::new(RATE);
    let mut fed = stretch.feed(0.0, &sound);
    assert!(stretch.step(1.5));
    fed += stretch.feed(0.0, &sound[fed * SOURCE_CHANNELS..]);
    assert!(stretch.wants() == 0 && fed > 0);
    assert!(!stretch.step(1.5), "half a window is waiting");
    stretch.take(1);
    assert!(!stretch.step(1.5));
    stretch.take(usize::MAX);
    assert!(stretch.ready().is_empty());
    assert!(stretch.step(1.5));
}

#[test]
fn back_at_its_own_speed_it_goes_on_from_where_the_speed_got_it() {
    let sound = tone(440.0, 1.0);
    let mut stretch = Stretch::new(RATE);
    let (_, fast) = play(&mut stretch, &sound[..sound.len() / 2], 4.0);
    let (_, then) = play(&mut stretch, &sound, 1.0);
    let (got, next) = (fast.last().unwrap(), then[0]);
    let hop = 0.02;
    // No further back than the search reaches.
    assert!(next >= got + hop - 0.01, "from {got} back to {next}");
    // It settles onto where the sound goes on, within the search; then
    // it plays on as it is.
    assert!((then[1] - then[0] - hop).abs() <= 0.01);
    for pair in then[1..].windows(2) {
        assert!(
            (pair[1] - pair[0] - hop).abs() < 1e-9,
            "at its own speed: {pair:?}"
        );
    }
}

/// Finished, as nothing more is coming, it's heard to the end of what it
/// was fed, a window after another, the times it says heard up to it, and
/// lets go: it holds nothing, gives no time, and has none queued.
#[test]
fn finished_it_is_heard_to_the_end_of_its_sound_and_lets_go() {
    let sound = tone(440.0, 0.5);
    for speed in [0.5, 1.0, 1.5, 2.0, 4.0] {
        let mut stretch = Stretch::new(RATE);
        let (mut fed, mut heard, mut times) = (0, 0, Vec::new());
        loop {
            let pts = fed as f64 / f64::from(RATE);
            fed += stretch.feed(pts, &sound[fed * SOURCE_CHANNELS..]);
            if fed * SOURCE_CHANNELS == sound.len() && stretch.wants() > 0 {
                stretch.finish();
            }
            if stretch.is_finishing() {
                let queued = stretch.queued(true);
                let left = stretch.read_pts().map_or(0.0, |at| 0.5 - at);
                assert!((queued - left).abs() < 1e-9, "{queued} s, not {left}");
            }
            if !stretch.step(speed) {
                break;
            }
            times.push(stretch.read_pts().unwrap());
            heard += stretch.ready().len() / SOURCE_CHANNELS;
            stretch.take(usize::MAX);
        }
        let hop = stretch.hop as f64 / f64::from(RATE);
        let seconds = heard as f64 / f64::from(RATE);
        let expected = 0.5 / speed;
        assert!(
            seconds >= expected && seconds - expected <= hop,
            "at {speed}: {seconds} s, not {expected}"
        );
        let last = *times.last().unwrap();
        assert!(
            last < 0.5 && last >= 0.5 - hop * speed,
            "at {speed}: {last}"
        );
        assert!(!stretch.is_active(), "at {speed}");
        assert_eq!(stretch.read_pts(), None, "at {speed}");
        assert_eq!(stretch.queued(true), 0.0, "at {speed}");
    }
}

#[test]
fn faster_and_slower_go_through_the_speeds_and_stop_at_their_ends() {
    let mut up = vec![MIN_SPEED];
    while *up.last().unwrap() < MAX_SPEED {
        up.push(next_speed(*up.last().unwrap(), true));
    }
    assert_eq!(up, SPEEDS);
    assert_eq!(next_speed(MAX_SPEED, true), MAX_SPEED);
    let mut down = vec![MAX_SPEED];
    while *down.last().unwrap() > MIN_SPEED {
        down.push(next_speed(*down.last().unwrap(), false));
    }
    down.reverse();
    assert_eq!(down, SPEEDS);
    assert_eq!(next_speed(MIN_SPEED, false), MIN_SPEED);
}

#[test]
fn from_between_two_speeds_they_go_to_the_next_either_way() {
    assert_eq!(next_speed(1.1, true), 1.25);
    assert_eq!(next_speed(1.1, false), 1.0);
    assert_eq!(next_speed(2.5, true), 3.0);
    assert_eq!(next_speed(2.5, false), 2.0);
    // What a speed kept as `f32` reads back as is that speed.
    assert_eq!(next_speed(f64::from(1.25f32), true), 1.5);
}

#[test]
fn a_speed_says_how_many_times_as_fast() {
    assert_eq!(speed_text(1.0), "1×");
    assert_eq!(speed_text(0.25), "0.25×");
    assert_eq!(speed_text(1.5), "1.5×");
    assert_eq!(speed_text(f64::from(1.1f32)), "1.1×");
}
