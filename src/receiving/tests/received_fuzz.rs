use gpui::TestAppContext;
use hegel::TestCase;
use hegel::generators as gs;
use peers::{Changes, Load, Pick, Sender, State};

/// An ask of a sender, on a thread of its own.
type Asking = Box<dyn FnOnce(&Sender) -> peers::Result<()> + Send>;

use crate::receiving::tests::{app, connected, load_of, meanwhile, windows};

/// What a sender asks: of what's right, and of what a receiver refuses.
#[derive(Debug, Clone)]
enum Ask {
    Load {
        web: bool,
        start: f64,
        volume: f32,
        autoplay: bool,
    },
    Play,
    Pause,
    Seek(f64),
    Volume(f32, bool),
    Tracks,
    Subtitles,
    Changes,
    Status,
}

/// Any time: often within the clip, about its start, or not a number.
fn time(tc: &TestCase) -> f64 {
    tc.draw(hegel::one_of!(
        gs::sampled_from(vec![0.0, -0.0, 0.5, 1e9, -0.5, f64::NAN, f64::INFINITY]),
        gs::floats::<f64>().min_value(-1.0).max_value(5.0),
        gs::floats::<f64>(),
    ))
}

/// Any volume: often from 0 to 1, at its ends, or not a number.
fn volume(tc: &TestCase) -> f32 {
    tc.draw(hegel::one_of!(
        gs::sampled_from(vec![0.0f32, -0.0, 1.0, -0.1, 1.5, f32::NAN, f32::INFINITY]),
        gs::floats::<f32>().min_value(0.0).max_value(1.0),
        gs::floats::<f32>(),
    ))
}

fn ask(tc: &TestCase) -> Ask {
    match tc.draw(gs::integers::<u8>().max_value(10)) {
        0..=2 => {
            // Mostly right, so one load often follows another.
            let right = tc.draw(gs::weighted_booleans(0.7));
            Ask::Load {
                web: right || tc.draw(gs::booleans()),
                start: if right { 0.0 } else { time(tc) },
                volume: if right { 1.0 } else { volume(tc) },
                autoplay: tc.draw(gs::booleans()),
            }
        }
        3 => Ask::Play,
        4 => Ask::Pause,
        5 => Ask::Seek(time(tc)),
        6 => Ask::Volume(volume(tc), tc.draw(gs::booleans())),
        7 => Ask::Tracks,
        8 => Ask::Subtitles,
        9 => Ask::Changes,
        _ => Ask::Status,
    }
}

/// Whether `time` is one a receiver goes to: finite, not before the start.
fn a_time(time: f64) -> bool {
    time.is_finite() && time >= 0.0
}

/// Whether a receiver takes `volume`: 0 to 1.
fn a_volume(volume: f32) -> bool {
    (0.0..=1.0).contains(&volume)
}

/// What a paired sender asks, in any order, of what's right and of what's
/// not, is answered: done where it's right and something plays, else
/// refused, with the cast going on. What's loaded plays in a window of its
/// own, each load in place of the one before, in the same window; nothing
/// playing, its state is ended. Once the sender stops, its window closes.
#[hegel::test(test_cases = 40)]
fn what_a_paired_sender_asks_in_any_order_is_done_or_refused(tc: TestCase) {
    let mut cx = TestAppContext::single();
    let (_, mut cx) = app(&mut cx, true);
    let before = windows(&mut cx);
    let (sender, _events) = connected(&mut cx);
    let sender = std::sync::Arc::new(sender);
    let clip = load_of("clip.mp4");
    let mut playing = false;
    // The window what's cast plays in, once it's loaded.
    let mut cast_in = None;
    for _ in 0..tc.draw(gs::integers::<usize>().min_value(1).max_value(10)) {
        let ask = ask(&tc);
        let (done, right) = match ask.clone() {
            Ask::Load {
                web,
                start,
                volume,
                autoplay,
            } => {
                let load = Load {
                    url: if web {
                        clip.url.clone()
                    } else {
                        "file:///etc/passwd".into()
                    },
                    start,
                    volume,
                    autoplay,
                    ..clip.clone()
                };
                let sender = sender.clone();
                let done = meanwhile(&mut cx, move || sender.load(&load)).is_ok();
                (done, web && a_time(start) && a_volume(volume))
            }
            Ask::Status => {
                let sender = sender.clone();
                let status = meanwhile(&mut cx, move || sender.status());
                if !playing {
                    assert_eq!(status.as_ref().map(|s| s.state).ok(), Some(State::Ended));
                }
                (status.is_ok(), true)
            }
            ask => {
                let (asking, right): (Asking, bool) = match ask {
                    Ask::Play => (Box::new(Sender::play), true),
                    Ask::Pause => (Box::new(Sender::pause), true),
                    Ask::Seek(time) => (Box::new(move |s| s.seek(time)), a_time(time)),
                    Ask::Volume(volume, muted) => (
                        Box::new(move |s| s.set_volume(volume, muted)),
                        a_volume(volume),
                    ),
                    Ask::Tracks => (
                        Box::new(|s| s.set_tracks(Pick::Default, Pick::Default)),
                        true,
                    ),
                    Ask::Subtitles => (Box::new(|s| s.set_subtitles(None)), true),
                    _ => (Box::new(|s| s.set_changes(&Changes::default())), true),
                };
                let sender = sender.clone();
                let done = meanwhile(&mut cx, move || asking(&sender)).is_ok();
                (done, right && playing)
            }
        };
        assert_eq!(done, right, "{ask:?}, playing: {playing}");
        if matches!(ask, Ask::Load { .. }) && done {
            playing = true;
        }
        let opened: Vec<_> = windows(&mut cx)
            .into_iter()
            .filter(|window| !before.contains(window))
            .collect();
        assert_eq!(opened.len(), usize::from(playing), "{ask:?}");
        if let Some(&window) = opened.first() {
            assert_eq!(
                *cast_in.get_or_insert(window),
                window,
                "{ask:?} in its window"
            );
        }
    }

    let sender = std::sync::Arc::into_inner(sender).unwrap();
    meanwhile(&mut cx, move || sender.stop());
    crate::testing::wait_until(&mut cx, |cx| windows(cx) == before);
    cx.run_until_parked();
    cx.quit();
}
