use std::time::{Duration, SystemTime};

use gpui::{Modifiers, MouseExitEvent, Pixels, TestAppContext, VisualTestContext, point, px};

use super::{Place, behind_label, time_label, time_text};
use crate::media::chapters::Chapter;
use crate::settings::{Save, Settings, TimeDuration, TimePrecision, TimeShown};
use crate::testing::{self, checked, click, fixture, right_click, shows};
use crate::time;
use crate::ui::components::ComponentSize;
use crate::ui::theme::controls::SLIDER_KNOB;
use crate::ui::theme::motion::MOUSE_IDLE;

/// A file `position` seconds in of one `duration` long, of a video at 25
/// frames a second, playing at its speed at `now`.
fn place(position: f64, duration: Option<f64>, now: SystemTime) -> Place {
    Place {
        position,
        duration,
        rate: Some(25.0),
        speed: 1.0,
        now,
    }
}

#[test]
fn the_time_says_which_chapter_it_is_in() {
    let chapter = |start: f64, title: &str| Chapter {
        start,
        end: start + 60.0,
        title: Some(title.to_owned()),
    };
    let chapters = [chapter(0.0, "Opening"), chapter(60.0, "Middle")];
    let now = SystemTime::now();
    let shown = TimeShown::default();
    assert_eq!(
        time_label(&place(75.0, Some(120.0), now), shown, &chapters),
        "1:15 / 2:00 · Middle"
    );
    assert_eq!(
        time_label(&place(75.0, Some(120.0), now), shown, &chapters[..1]),
        "1:15 / 2:00",
        "not for a file of one part"
    );
    assert_eq!(time_label(&place(5.0, None, now), shown, &[]), "0:05");
}

#[test]
fn a_live_stream_behind_says_by_how_much() {
    assert_eq!(behind_label(30.4), "−0:30");
    assert_eq!(behind_label(3725.0), "−1:02:05");
}

#[test]
fn the_time_shows_as_precisely_as_asked() {
    let shown = |seconds, precision, rate| time_text(seconds, precision, rate);
    assert_eq!(shown(83.4567, TimePrecision::Seconds, Some(25.0)), "1:23");
    assert_eq!(
        shown(83.4567, TimePrecision::Milliseconds, None),
        "1:23.457"
    );
    assert_eq!(
        shown(3723.0, TimePrecision::Milliseconds, None),
        "1:02:03.000"
    );
    // Frames as timecode, its hours always, the frame it's on in its
    // second however its time lands either side of it.
    for (seconds, rate, timecode) in [
        (83.48, 25.0, "0:01:23:12"),
        (1.04, 25.0, "0:00:01:01"),
        (1.0399999, 25.0, "0:00:01:01"),
        (1.9999999, 25.0, "0:00:02:00"),
        (0.96, 25.0, "0:00:00:24"),
        (0.99999, 25.0, "0:00:00:24"),
        (3723.5, 50.0, "1:02:03:25"),
        (29.0 / 29.97, 29.97, "0:00:00:29"),
        (30.0 / 29.97, 29.97, "0:00:01:00"),
        (-1.0, 25.0, "0:00:00:00"),
    ] {
        assert_eq!(
            shown(seconds, TimePrecision::Frames, Some(rate)),
            timecode,
            "{seconds} at {rate}"
        );
    }
    // Sound has no frames: milliseconds.
    assert_eq!(shown(83.4567, TimePrecision::Frames, None), "1:23.457");
    assert_eq!(shown(1.5, TimePrecision::Frames, Some(0.0)), "0:01.500");
}

#[test]
fn after_where_it_is_how_long_it_is_or_how_long_is_left() {
    let now = SystemTime::now();
    let left = TimeShown {
        duration: TimeDuration::Left,
        ..TimeShown::default()
    };
    assert_eq!(
        time_label(&place(75.0, Some(120.0), now), left, &[]),
        "1:15 / −0:45"
    );
    assert_eq!(
        time_label(&place(120.0, Some(120.0), now), left, &[]),
        "2:00 / −0:00",
        "at its end"
    );
    assert_eq!(time_label(&place(5.0, None, now), left, &[]), "0:05");
    let frames = TimeShown {
        precision: TimePrecision::Frames,
        ..left
    };
    assert_eq!(
        time_label(&place(75.48, Some(120.0), now), frames, &[]),
        "0:01:15:12 / −0:00:44:13"
    );
}

#[test]
fn when_it_ends_is_the_time_of_day_it_will_at_the_speed_it_plays() {
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_765_000_000);
    let ends = TimeShown {
        ends: true,
        ..TimeShown::default()
    };
    let chapters = [
        Chapter {
            start: 0.0,
            end: 1800.0,
            title: Some("Opening".to_owned()),
        },
        Chapter {
            start: 1800.0,
            end: 3600.0,
            title: Some("Middle".to_owned()),
        },
    ];
    let at = |minutes: u64| time::of_day(now + Duration::from_secs(minutes * 60));
    assert_eq!(
        time_label(&place(600.0, Some(3600.0), now), ends, &chapters),
        format!("10:00 / 1:00:00 · ends {} · Opening", at(50))
    );
    let twice = Place {
        speed: 2.0,
        ..place(600.0, Some(3600.0), now)
    };
    assert_eq!(
        time_label(&twice, ends, &[]),
        format!("10:00 / 1:00:00 · ends {}", at(25)),
        "twice as fast, in half the time"
    );
    assert_eq!(
        time_label(&place(3600.0, Some(3600.0), now), ends, &[]),
        "1:00:00 / 1:00:00",
        "at its end, it's ended"
    );
    assert_eq!(
        time_label(&place(600.0, None, now), ends, &[]),
        "10:00",
        "not knowing how long it is"
    );
}

#[test]
fn a_file_said_to_end_past_where_a_clock_counts_says_no_time_it_ends() {
    // As a device cast to may say how long it is.
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_765_000_000);
    let ends = TimeShown {
        ends: true,
        ..TimeShown::default()
    };
    for duration in [1e19, 2e19, 1e300, f64::MAX] {
        let label = time_label(&place(600.0, Some(duration), now), ends, &[]);
        assert!(!label.contains("ends"), "{label}");
    }
}

/// The text drawn in the element tagged `selector`.
fn drawn_in(cx: &mut VisualTestContext, selector: &'static str) -> String {
    let room = testing::find(cx, selector);
    testing::painted(cx)
        .into_iter()
        .find(|(_, at)| room.contains(&at.origin))
        .map(|(text, _)| text.to_string())
        .unwrap_or_default()
}

/// The time under the seek bar of `cx`'s block, as it's drawn.
fn drawn_time(cx: &mut VisualTestContext) -> String {
    testing::hover(cx, "block-0");
    drawn_in(cx, "time")
}

/// Over `file` opened in a window whose text the machine's fonts draw,
/// paused, its time shown as precisely as `precision` says: the time
/// under its seek bar as it's drawn, how wide, sought to each of `times`.
fn times_drawn(file: &str, precision: TimePrecision, times: &[f64]) -> Vec<(String, Pixels)> {
    let mut app = TestAppContext::with_native_text();
    let (window, mut cx) = testing::start(&mut app);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture(file)], cx)
        })
        .unwrap();
    let started = testing::wait_until(&mut cx, |cx| testing::all_started(window, 1, cx));
    assert!(started, "{file} opens");
    let block = window
        .read_with(&cx, |player_window, _| player_window.players()[0].clone())
        .unwrap();
    block.update(&mut cx, |block, _| block.pause());
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.time.precision = precision));
    (times.iter())
        .map(|&time| {
            block.update(&mut cx, |block, cx| block.seek_to(time, cx));
            cx.run_until_parked();
            testing::hover(&mut cx, "block-0");
            let room = testing::find(&mut cx, "time");
            (testing::painted(&mut cx).into_iter())
                .find(|(_, at)| room.contains(&at.origin))
                .map(|(text, at)| (text.to_string(), at.size.width))
                .expect("the time drawn")
        })
        .collect()
}

/// That each of `drawn` is as wide as the first.
fn as_wide(drawn: &[(String, Pixels)]) {
    let wide = drawn[0].1;
    assert!(wide > px(0.), "drawn: {drawn:?}");
    for (text, width) in drawn {
        assert!(
            (*width - wide).abs() < px(0.01),
            "{text}: {width:?}, not {wide:?}"
        );
    }
}

#[test]
fn the_time_stays_put_from_frame_to_frame_its_digits_as_wide_as_each_other() {
    let drawn = times_drawn(
        "clip-one-key.mp4",
        TimePrecision::Frames,
        &[0.0, 1.44, 4.0, 5.56],
    );
    let said: Vec<_> = drawn.iter().map(|(text, _)| text.as_str()).collect();
    assert_eq!(
        said,
        [
            "0:00:00:00 / 0:00:06:00",
            "0:00:01:11 / 0:00:06:00",
            "0:00:04:00 / 0:00:06:00",
            "0:00:05:14 / 0:00:06:00",
        ]
    );
    as_wide(&drawn);
}

#[test]
fn sound_with_no_frames_to_count_stays_put_in_milliseconds() {
    // Frames asked for, sound has none: milliseconds, as even.
    let times = [0.0, 0.111, 0.444];
    let drawn = times_drawn("tone.m4a", TimePrecision::Frames, &times);
    for ((text, _), at) in drawn.iter().zip(times) {
        let said = time_text(at, TimePrecision::Milliseconds, None);
        assert!(text.starts_with(&format!("{said} / ")), "{text} at {at}");
    }
    as_wide(&drawn);
}

/// How the time shows, as Settings have it.
fn time_shown(cx: &mut VisualTestContext) -> TimeShown {
    cx.update(|_, cx| cx.global::<Settings>().time)
}

/// Pick the row of the time's menu tagged `row`, right-clicking the time
/// to open it; it closes.
fn pick(cx: &mut VisualTestContext, row: &'static str) {
    testing::hover(cx, "block-0");
    right_click(cx, "time");
    assert!(shows(cx, row), "{row} in the menu");
    click(cx, row);
    cx.run_until_parked();
    assert!(!shows(cx, row), "the menu closes");
}

#[gpui::test]
fn right_clicked_the_time_picks_how_it_shows(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip-one-key.mp4")], cx)
        })
        .unwrap();
    let started = testing::wait_until(&mut cx, |cx| testing::all_started(window, 1, cx));
    assert!(started, "it opens");
    // Paused where it is, six seconds long, at 25 frames a second.
    let block = window
        .read_with(&cx, |player_window, _| player_window.players()[0].clone())
        .unwrap();
    let at = block.update(&mut cx, |block, _| {
        block.pause();
        block.bar_position()
    });
    cx.run_until_parked();
    let text = |seconds, precision| time_text(seconds, precision, Some(25.0));
    let (millis, frames) = (TimePrecision::Milliseconds, TimePrecision::Frames);
    assert_eq!(drawn_time(&mut cx), "0:00 / 0:06");

    testing::hover(&mut cx, "block-0");
    right_click(&mut cx, "time");
    assert!(checked(&mut cx, "time-seconds"), "as it shows");
    assert!(checked(&mut cx, "time-total"));
    assert!(!checked(&mut cx, "time-ends"));
    assert!(!checked(&mut cx, "time-milliseconds"));
    // Open, it stays with the mouse gone, resting.
    cx.simulate_event(MouseExitEvent {
        position: point(px(-4.), px(-4.)),
        pressed_button: None,
        modifiers: Modifiers::none(),
    });
    cx.executor().advance_clock(MOUSE_IDLE * 2);
    cx.run_until_parked();
    assert!(shows(&mut cx, "time-seconds"), "the mouse gone");
    // Right-clicked again, it closes.
    right_click(&mut cx, "time");
    cx.run_until_parked();
    assert!(!shows(&mut cx, "time-seconds"));

    pick(&mut cx, "time-milliseconds");
    assert_eq!(time_shown(&mut cx).precision, TimePrecision::Milliseconds);
    assert_eq!(
        drawn_time(&mut cx),
        format!("{} / 0:06.000", text(at, millis))
    );
    pick(&mut cx, "time-left");
    assert_eq!(time_shown(&mut cx).duration, TimeDuration::Left);
    let left = |precision| format!("{} / −{}", text(at, precision), text(6.0 - at, precision));
    assert_eq!(drawn_time(&mut cx), left(millis));
    pick(&mut cx, "time-frames");
    assert_eq!(drawn_time(&mut cx), left(frames));
    pick(&mut cx, "time-ends");
    assert!(time_shown(&mut cx).ends);
    let drawn = drawn_time(&mut cx);
    assert!(
        drawn.starts_with(&format!("{} · ends ", left(frames))),
        "{drawn}"
    );
    testing::hover(&mut cx, "block-0");
    right_click(&mut cx, "time");
    assert!(checked(&mut cx, "time-frames") && checked(&mut cx, "time-left"));
    assert!(checked(&mut cx, "time-ends"));
    right_click(&mut cx, "time");
    pick(&mut cx, "time-ends");
    pick(&mut cx, "time-total");
    pick(&mut cx, "time-seconds");
    assert_eq!(time_shown(&mut cx), TimeShown::default());
    assert_eq!(drawn_time(&mut cx), "0:00 / 0:06");
}

#[gpui::test]
fn the_seek_bar_tells_the_time_under_the_mouse_and_its_chapter(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip-chapters.mkv")], cx)
        })
        .unwrap();
    let started = testing::wait_until(&mut cx, |cx| testing::all_started(window, 1, cx));
    assert!(started, "it opens");
    let block = window
        .read_with(&cx, |player_window, _| player_window.players()[0].clone())
        .unwrap();
    // Paused, its controls show.
    let duration = block.update(&mut cx, |block, _| {
        block.pause();
        block.duration().unwrap()
    });
    testing::hover(&mut cx, "block-0");
    let bar = testing::find(&mut cx, "seek");
    // Where the knob would be at `time`: it's inset by half its size.
    let inset = ComponentSize::Medium.pick(SLIDER_KNOB) / 2.;
    let hover_at = |cx: &mut VisualTestContext, time: f64| {
        let travel = bar.size.width - inset * 2.;
        let at = point(
            bar.left() + inset + travel * (time / duration) as f32,
            bar.center().y,
        );
        cx.simulate_mouse_move(at, None, Modifiers::none());
        cx.run_until_parked();
        drawn_in(cx, "seek-tip")
    };

    for (time, tip) in [
        (0.4, "0:00 · Opening"),
        (1.1, "0:01 · Middle"),
        (1.7, "0:01 · End"),
    ] {
        assert_eq!(hover_at(&mut cx, time), tip, "at {time}");
    }
    // As precisely as the time under it shows.
    let precisely = |cx: &mut VisualTestContext, precision| {
        cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.time.precision = precision));
    };
    precisely(&mut cx, TimePrecision::Milliseconds);
    assert_eq!(hover_at(&mut cx, 1.1), "0:01.100 · Middle");
    precisely(&mut cx, TimePrecision::Frames);
    assert_eq!(hover_at(&mut cx, 1.1), "0:00:01:02 · Middle");
    // Its chapter only as Settings mark them.
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.chapter_marks = false));
    assert_eq!(hover_at(&mut cx, 1.1), "0:00:01:02");
}
