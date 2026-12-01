use gpui::{
    Bounds, Entity, Pixels, ScrollDelta, ScrollWheelEvent, SharedString, TestAppContext,
    VisualTestContext, point, px, size,
};

use super::*;
use crate::media::details::{AudioDetails, ContainerDetails, VideoDetails};
use crate::settings::{PanelLook, Settings};
use crate::ui::testing::{self, find, fixture};
use crate::ui::workspace::TOOLBAR_SPACE;

#[test]
fn numbers_read_as_people_write_them() {
    assert_eq!(bit_rate(128_000), "128 kb/s");
    assert_eq!(bit_rate(2_410_000), "2.4 Mb/s");
    assert_eq!(bit_rate(3_000_000), "3 Mb/s");
    assert_eq!(sample_rate(48_000), "48 kHz");
    assert_eq!(sample_rate(44_100), "44.1 kHz");
    assert_eq!(decimals(29.97002997, 3), "29.97");
    assert_eq!(decimals(25.0, 3), "25");
    assert_eq!(time(12.34), "0:12.3");
    assert_eq!(time(3723.0), "1:02:03.0");
    assert_eq!(milliseconds(0.0021), "+2 ms");
    assert_eq!(milliseconds(-0.0001), "+0 ms");
    assert_eq!(milliseconds(-0.003), "-3 ms");
    assert_eq!(seconds(0.05, 2), "+0.05 s");
    assert_eq!(seconds(-0.001, 2), "+0.00 s");
}

fn facts(info: &MediaInfo) -> Facts<'_> {
    Facts {
        source: "/media/clip.mp4".to_owned(),
        info: Some(info),
        stats: PlaybackStats {
            shown_fps: 30.0,
            shown: 300,
            dropped: 2,
            lateness: Some(0.004),
            queued_frames: 8,
            queued_audio: 0.5,
            read_ahead: 1.25,
        },
        position: 12.0,
        duration: Some(60.0),
        picture: Some(("GPU surface", (1280, 720))),
        output_rate: Some(48_000),
        audio_delay: 0.0,
        subtitle_delay: 0.0,
        buffering: false,
        network: false,
    }
}

#[test]
fn shows_the_file_its_streams_and_how_they_play() {
    let info = MediaInfo {
        duration: Some(60.0),
        has_video: true,
        has_audio: true,
        frame_rate: Some(30_000.0 / 1001.0),
        video_codec: Some("h264".to_owned()),
        audio_codec: Some("aac".to_owned()),
        hardware: Some("VideoToolbox"),
        container: ContainerDetails {
            format: "QuickTime / MOV".to_owned(),
            bit_rate: Some(2_500_000),
        },
        video_details: Some(VideoDetails {
            profile: Some("High".to_owned()),
            coded_size: (1280, 720),
            pixel_format: Some("yuv420p"),
            matrix: Some("bt709"),
            primaries: Some("bt709"),
            transfer: Some("bt709"),
            full_range: Some(false),
            ycbcr: None,
            bit_rate: Some(2_300_000),
            dolby_vision: false,
        }),
        audio_details: Some(AudioDetails {
            profile: Some("LC".to_owned()),
            sample_rate: 48_000,
            channels: 2,
            layout: Some("stereo".to_owned()),
            sample_format: Some("fltp"),
            bits: None,
            bit_rate: Some(128_000),
        }),
        ..MediaInfo::default()
    };
    let sections = sections(&facts(&info));
    let rows: Vec<String> = sections
        .iter()
        .flatten()
        .map(|(label, value)| format!("{label}: {value}"))
        .collect();
    assert_eq!(
        rows,
        [
            "File: /media/clip.mp4",
            "Format: QuickTime / MOV · 2.5 Mb/s",
            "Time: 0:12.0 / 1:00.0",
            "Read: 1.2 s",
            "Video: h264 High · 1280×720 · yuv420p · 29.97 fps · 2.3 Mb/s",
            "Color: bt709 · bt709 · bt709 · video range",
            "Decoder: VideoToolbox → 1280×720 GPU surface",
            "Shown: 30 fps · 2 dropped · +4 ms vs clock",
            "Queued: 8 frames",
            "Audio: aac LC · 48 kHz · stereo · fltp · 128 kb/s",
            "Output: 48 kHz stereo · 0.50 s queued",
            "Delay: +0.00 s",
        ]
    );
    assert_eq!(sections.len(), 3);
}

#[test]
fn hdr_and_live_streams_say_so() {
    let info = MediaInfo {
        live: true,
        has_video: true,
        video_codec: Some("hevc".to_owned()),
        video_details: Some(VideoDetails {
            coded_size: (3840, 2160),
            transfer: Some("smpte2084"),
            primaries: Some("bt2020"),
            ..VideoDetails::default()
        }),
        ..MediaInfo::default()
    };
    let mut facts = facts(&info);
    facts.network = true;
    facts.buffering = true;
    let rows: Vec<String> = sections(&facts)
        .into_iter()
        .flatten()
        .map(|(label, value)| format!("{label}: {value}"))
        .collect();
    assert!(rows.contains(&"Time: 0:12.0 · live".to_owned()));
    assert!(rows.contains(&"Downloaded: 1.2 s · buffering".to_owned()));
    assert!(rows.contains(&"Color: HDR PQ · bt2020".to_owned()));
}

/// A block playing a clip, its console showing.
fn console_on(cx: &mut TestAppContext) -> (VisualTestContext, Entity<PlayerView>) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |workspace, _, cx| {
            workspace.open_paths(vec![fixture("clip-languages.mkv")], cx)
        })
        .unwrap();
    let started = testing::wait_until(&mut cx, |cx| testing::all_started(window, 1, cx));
    assert!(started, "it opens");
    let block = window
        .read_with(&cx, |workspace, _| workspace.players()[0].clone())
        .unwrap();
    block.update(&mut cx, |view, cx| view.turn_console(|_| true, cx));
    (cx, block)
}

/// What the console's lines are about, top to bottom, for a file with
/// video and sound.
const LABELS: [&str; 11] = [
    "File", "Format", "Time", "Read", "Video", "Decoder", "Shown", "Queued", "Audio", "Output",
    "Delay",
];

/// A line of the console as drawn: its label, where, what's beside it and
/// where.
struct Drawn {
    label: &'static str,
    at: Bounds<Pixels>,
    value: SharedString,
    value_at: Bounds<Pixels>,
}

/// The console's lines as drawn, its labels' order, whether showing or
/// scrolled out of sight.
fn drawn(cx: &mut VisualTestContext, console: Bounds<Pixels>) -> Vec<Drawn> {
    let painted = testing::painted(cx);
    let within = |bounds: &Bounds<Pixels>| {
        console.left() <= bounds.left() && bounds.left() < console.right()
    };
    LABELS
        .iter()
        .map(|&label| {
            let (_, at) = painted
                .iter()
                .find(|(text, at)| text == label && within(at))
                .unwrap_or_else(|| panic!("{label:?} isn't drawn"));
            let (value, value_at) = painted
                .iter()
                .find(|(_, beside)| {
                    within(beside) && beside.top() == at.top() && beside.left() > at.right()
                })
                .unwrap_or_else(|| panic!("nothing is drawn beside {label:?}"));
            Drawn {
                label,
                at: *at,
                value: value.clone(),
                value_at: *value_at,
            }
        })
        .collect()
}

#[gpui::test]
fn the_console_draws_each_value_beside_its_label_wrapped_only_where_narrow(
    cx: &mut TestAppContext,
) {
    let (mut cx, _) = console_on(cx);
    for (width, height) in [(900., 700.), (300., 220.), (200., 160.)] {
        cx.simulate_resize(size(px(width), px(height)));
        let console = find(&mut cx, "console");
        let lines = drawn(&mut cx, console);
        assert!(
            lines.is_sorted_by(|a, b| a.at.top() < b.at.top()),
            "{width}×{height}: in order"
        );
        for Drawn {
            label,
            at,
            value,
            value_at,
        } in &lines
        {
            let padding = at.left() - console.left();
            let room = console.right() - padding - value_at.left();
            assert!(
                value_at.left() >= at.left() + LABEL_WIDTH,
                "{width}×{height}: {label:?}'s value is past its labels' column"
            );
            assert!(
                value_at.size.width > px(0.) && value_at.right() <= console.right() - padding,
                "{width}×{height}: {label:?}'s value {value:?} is drawn within, at {value_at:?} in {console:?}"
            );
            // Monospaced: each letter as wide as the label's.
            let letter = at.size.width / label.chars().count() as f32;
            let whole = letter * value.chars().count() as f32;
            let rows = (value_at.size.height / at.size.height).round();
            if whole <= room {
                assert_eq!(rows, 1., "{width}×{height}: {value:?} fits on a line");
            } else {
                // Wrapped at spaces, so no more than twice the rows it
                // would take filled.
                let filled = (whole / room).ceil();
                assert!(
                    rows > 1. && rows <= filled * 2.,
                    "{width}×{height}: {value:?} wraps in {rows} rows of {room:?}"
                );
            }
        }
        if width == 900. {
            let last = lines.last().unwrap();
            assert!(
                last.value_at.bottom() <= console.bottom(),
                "every line shows where it's tall enough"
            );
        }
    }
}

#[gpui::test]
fn a_console_too_short_for_its_lines_scrolls_to_them(cx: &mut TestAppContext) {
    let (mut cx, _) = console_on(cx);
    cx.simulate_resize(size(px(300.), px(220.)));
    let console = find(&mut cx, "console");
    let delay = |cx: &mut VisualTestContext| drawn(cx, console).last().unwrap().at;
    assert!(
        delay(&mut cx).bottom() > console.bottom(),
        "the last is out of sight"
    );
    cx.simulate_event(ScrollWheelEvent {
        position: console.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-1000.))),
        ..ScrollWheelEvent::default()
    });
    cx.run_until_parked();
    let last = delay(&mut cx);
    assert!(
        console.top() <= last.top() && last.bottom() <= console.bottom(),
        "and scrolled to: {last:?} in {console:?}"
    );
}

#[gpui::test]
fn the_console_stays_within_its_block_above_the_controls(cx: &mut TestAppContext) {
    let (mut cx, block) = console_on(cx);
    let clearance = block.read_with(&cx, |view, _| view.subtitle_clearance());
    // Blocks so big, under the toolbar where there's one.
    for (width, height) in [(900., 700.), (300., 220.), (200., 160.)] {
        cx.simulate_resize(size(px(width), px(height) + TOOLBAR_SPACE));
        let room = find(&mut cx, "block-0");
        let console = find(&mut cx, "console");
        assert!(
            console.origin.x >= room.origin.x + INSET && console.right() <= room.right() - INSET,
            "{width}×{height}: across, {console:?} in {room:?}"
        );
        assert!(
            console.origin.y >= room.origin.y + TOP
                && console.bottom() <= room.bottom() - clearance - INSET,
            "{width}×{height}: down, {console:?} in {room:?}"
        );
    }
}

#[gpui::test]
fn nothing_in_its_block_cuts_the_consoles_panel_short(cx: &mut TestAppContext) {
    let (mut cx, _) = console_on(cx);
    for look in [
        PanelLook::Frosted,
        PanelLook::Glass,
        PanelLook::Glow,
        PanelLook::Tint,
    ] {
        cx.update(|_, cx| Settings::update(cx, false, |s| s.panels = look));
        for (width, height) in [(900., 700.), (300., 220.), (200., 160.)] {
            cx.simulate_resize(size(px(width), px(height)));
            let block = find(&mut cx, "block-0");
            let console = find(&mut cx, "console");
            let clips = cx.update(|window, _| window.painted_backdrop_clips());
            let [_, draws, clip] = clips
                .into_iter()
                .find(|[shape, ..]| shape.contains(&console.center()))
                .unwrap_or_else(|| panic!("{look:?}: the console shows the video through it"));
            // All of it the block has room for: its halo, round its corners,
            // and its lines scrolled within it.
            let shown = draws.intersect(&block);
            assert!(
                clip.contains(&shown.origin) && clip.contains(&shown.bottom_right()),
                "{look:?}, {width}×{height}: drawn to {draws:?}, cut to {clip:?}"
            );
        }
    }
}
