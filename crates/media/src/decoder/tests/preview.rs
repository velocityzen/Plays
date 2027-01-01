use std::cell::RefCell;
use std::ops::Deref;
use std::path::Path;

use futures::FutureExt as _;

use super::hooks::Watched;
use super::*;
use crate::frame_cache::FrameCache;
use crate::testing::made::{damaged, damaged_within};
use crate::testing::{Gate, fixture, until};
use ::hdr::ToneCurve;

fn options(hardware: bool) -> DecodeOptions {
    crate::decoder::tests::decoding(None, hardware)
}

/// Previews, and the stream they're asked for spots of.
pub(super) struct Previewing {
    preview: RefCell<Preview>,
    watched: Watched,
    of: Ask,
}

impl Previewing {
    /// Of the video stream `stream`, the player's pick `pick`, `end` long.
    fn of(preview: Preview, stream: usize, pick: u64, end: f64) -> Self {
        Self {
            watched: preview.watched(),
            preview: RefCell::new(preview),
            of: Ask {
                time: 0.0,
                stream,
                pick,
                colors: None,
                start: 0.0,
                end: Some(end),
            },
        }
    }

    fn at(&self, time: f64) -> Previewed {
        self.preview.borrow_mut().at(Ask { time, ..self.of })
    }

    fn hear(&self) {
        self.preview.borrow_mut().hear();
    }

    /// How many pictures it keeps, with all that's made by now.
    fn kept(&self) -> usize {
        self.hear();
        self.preview.borrow().kept()
    }

    /// Let go of it: what's left to look at.
    fn let_go(self) -> Watched {
        self.watched
    }
}

impl Deref for Previewing {
    type Target = Watched;

    fn deref(&self) -> &Watched {
        &self.watched
    }
}

/// Previews of `path`'s first stream, its video, `end` long, letting go
/// of what it holds after `idle` of `time`.
pub(super) fn previewing_with(
    path: &Path,
    end: f64,
    hardware: bool,
    idling: (Idle, Time),
) -> Previewing {
    let source = Source::File(path.to_path_buf());
    let nudge = Nudge::default();
    let preview = Preview::idling(source, options(hardware), idling, None, nudge);
    Previewing::of(preview, 0, 0, end)
}

/// Previews of `name`'s video, `end` long.
fn previewing(name: &str, end: f64, hardware: bool) -> Previewing {
    previewing_with(&fixture(name), end, hardware, (IDLE, Time::System))
}

/// What shows at `time` once it's settled.
fn settled(previewing: &Previewing, time: f64) -> Previewed {
    let mut last = Previewed::Coming;
    until(|| {
        last = previewing.at(time);
        is_settled(&last)
    });
    last
}

fn is_settled(previewed: &Previewed) -> bool {
    matches!(previewed, Previewed::Exact(_) | Previewed::Nothing)
}

/// The frame shown at `time` once it's settled.
#[track_caller]
pub(super) fn exact(previewing: &Previewing, time: f64) -> Thumbnail {
    match settled(previewing, time) {
        Previewed::Exact(thumbnail) => thumbnail,
        other => panic!("no picture at {time}: {other:?}"),
    }
}

/// Previewing done on the test's own thread, a spot at a time.
pub(super) struct ByHand {
    preview: Preview,
    previewer: Previewer,
    /// Asks the previewer, as nothing else does.
    orders: Arc<Orders>,
    end: f64,
}

impl ByHand {
    /// Of `name`'s video, `end` long.
    pub(super) fn new(name: &str, end: f64, hardware: bool) -> Self {
        let mut preview = previewing(name, end, hardware).preview.into_inner();
        let (orders, receiver) = mpsc::channel();
        let orders = Arc::new(Orders(orders));
        // So it starts no thread.
        preview.orders = Some(orders.clone());
        let line = Line {
            cache: None,
            control: preview.control.clone(),
            orders: receiver,
            tells: preview.tells.clone(),
            asked: Asked {
                ask: Self::of(end, 0.0),
                number: 0,
                at: Instant::now(),
                settled: true,
                nearest: None,
                taken: 0,
            },
            settled: None,
            made: 0,
            under_way: VecDeque::new(),
        };
        Self {
            preview,
            previewer: Previewer::new(line),
            orders,
            end,
        }
    }

    fn of(end: f64, time: f64) -> Ask {
        Ask {
            time,
            stream: 0,
            pick: 0,
            colors: None,
            start: 0.0,
            end: Some(end),
        }
    }

    fn ask(&self, time: f64) -> Ask {
        Self::of(self.end, time)
    }

    /// Ask for the spot at `time` anew, whatever was asked for before:
    /// what's worked on for it.
    fn asked(&mut self, time: f64) -> Asked {
        self.preview.spot = None;
        self.preview.at(self.ask(time));
        self.previewer.line.hear();
        // Made anew too where its picture is kept.
        self.previewer.line.asked
    }

    /// Work on the spot at `time`, asked for last, or `left` for another
    /// before the work starts.
    fn work_on(&mut self, time: f64, left: bool) {
        let asked = self.asked(time);
        if left {
            let another = Asked {
                number: asked.number + 1,
                ..asked
            };
            self.orders.0.send(Order::Show(another)).unwrap();
        }
        self.previewer.open(0, None).unwrap();
        let work = self.previewer.work.as_mut().unwrap();
        work.preview(asked, &mut self.previewer.line, "by hand");
        self.preview.hear();
    }

    /// The pointer passes `time`, elsewhere before a picture's made.
    pub(super) fn pass(&mut self, time: f64) {
        self.work_on(time, true);
    }

    /// The frame shown with the pointer resting at `time`.
    #[track_caller]
    pub(super) fn rest(&mut self, time: f64) -> Thumbnail {
        self.work_on(time, false);
        match self.showing(time) {
            Previewed::Exact(thumbnail) => thumbnail,
            other => panic!("no picture at {time}: {other:?}"),
        }
    }

    /// What shows at `time` as it's asked for, nothing made for it yet.
    fn showing_new(&mut self, time: f64) -> Previewed {
        self.preview.spot = None;
        self.showing(time)
    }

    /// What shows at `time` now.
    fn showing(&mut self, time: f64) -> Previewed {
        self.preview.at(self.ask(time))
    }

    /// The frames whose pictures are kept, in the order they were made.
    fn kept(&self) -> Vec<i64> {
        (self.preview.kept.pictures.iter())
            .map(|kept| frame(&kept.thumbnail))
            .collect()
    }

    /// How many times it decoded afresh, from a keyframe.
    fn starts(&self) -> usize {
        self.preview.watched().starts()
    }
}

/// When the frame `thumbnail` is of shows, to the frame of 25 a second.
pub(super) fn frame(thumbnail: &Thumbnail) -> i64 {
    (thumbnail.time * 25.0).round() as i64
}

pub(super) fn size(image: &RenderImage) -> (i32, i32) {
    let size = image.size(0);
    (size.width.0, size.height.0)
}

#[test]
fn its_picture_is_of_the_frame_at_the_spot() {
    for hardware in [false, true] {
        // Two seconds, a keyframe each, 25 frames a second.
        let previewing = previewing("clip.mp4", 2.0, hardware);
        for (time, shown) in [
            (0.0, 0),
            (0.5, 12),
            (0.03, 0),
            (1.01, 25),
            (1.03, 25),
            (1.99, 49),
            // At the end, and past it, the last frame.
            (2.0, 49),
            (5.0, 49),
        ] {
            let thumbnail = exact(&previewing, time);
            assert_eq!(frame(&thumbnail), shown, "at {time}, hardware {hardware}");
            // Smaller than its longer side at most, so as it is.
            assert_eq!(size(&thumbnail.image), (160, 120));
        }
    }
}

#[test]
fn far_past_its_keyframe_the_keyframe_shows_first_then_its_frame() {
    // One keyframe, at the start of 6 seconds.
    let previewing = previewing("clip-one-key.mp4", 6.0, false);
    assert_eq!(frame(&exact(&previewing, 5.01)), 125);
    let shown: Vec<_> = (previewing.shown().into_iter())
        .map(|(_, shown)| match shown {
            Previewed::Near(near) => ("near", frame(&near)),
            Previewed::Exact(exact) => ("exact", frame(&exact)),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(shown, [("near", 0), ("exact", 125)]);
    // Near it, its frame alone.
    assert_eq!(frame(&exact(&previewing, 0.3)), 7);
    assert!(matches!(
        previewing.shown().last(),
        Some((_, Previewed::Exact(_)))
    ));
    assert_eq!(previewing.shown().len(), 3);
}

#[test]
fn a_quick_move_shows_only_the_latest_spots_picture() {
    let previewing = previewing("clip-one-key.mp4", 6.0, false);
    // Faster than it decodes: each spot asked for once.
    let mut spots = 0;
    for step in 0..120 {
        let time = f64::from(step) * 0.05;
        spots += 1;
        match previewing.at(time) {
            Previewed::Coming | Previewed::Nothing => {}
            Previewed::Near(near) | Previewed::Far(near) => {
                assert!(near.time <= time, "{} at {time}", near.time);
            }
            Previewed::Exact(exact) => assert!(
                exact.time <= time + 1e-9 && time < exact.time + 0.04 + 1e-9,
                "{} at {time}",
                exact.time
            ),
        }
    }
    assert_eq!(frame(&exact(&previewing, f64::from(119) * 0.05)), 148);
    // What it showed was each time the spot asked for then, and the last
    // the latest's.
    let shown = previewing.shown();
    assert!(shown.windows(2).all(|pair| pair[0].0 <= pair[1].0));
    assert_eq!(shown.last().map(|(at, _)| *at), Some(spots));
}

#[test]
fn a_picture_coming_for_a_spot_no_longer_asked_for_isnt_shown() {
    let previewing = previewing("clip.mp4", 2.0, false);
    let first = exact(&previewing, 0.3);
    let second = exact(&previewing, 1.3);
    // The first spot's comes late, as one decoded on its way does.
    let late = Told::Shows {
        number: 1,
        previewed: Previewed::Exact(first),
        made: Some(made(0, Tone::Auto)),
    };
    previewing.preview.borrow_mut().take(late);
    match previewing.at(1.3) {
        Previewed::Exact(shown) => assert_eq!(shown.image.id, second.image.id),
        other => panic!("{other:?} shows"),
    }
}

#[test]
fn a_pointer_that_keeps_moving_has_a_picture_near_each_spot() {
    for hardware in [false, true] {
        // A keyframe a second, both ways along it, near keyframes and far.
        let mut keyed = ByHand::new("clip-no-duration.mkv", 12.0, hardware);
        let there = [0.1, 1.9, 3.2, 4.6, 6.5, 8.04, 10.9];
        let back = [9.7, 7.3, 5.5, 2.4];
        for &time in there.iter().chain(&back) {
            keyed.pass(time);
            let kept = keyed.kept();
            let nearest = (kept.iter())
                .map(|&frame| (frame as f64 / 25.0 - time).abs())
                .fold(f64::INFINITY, f64::min);
            // No further off than its keyframe.
            assert!(
                nearest <= time.fract() + 1e-6,
                "{nearest} s off {time}: {kept:?}, on the GPU {hardware}"
            );
        }
        // One keyframe for all of it: further on each few frames, though
        // it's given a packet or so at each spot.
        let mut whole = ByHand::new("clip-one-key.mp4", 6.0, hardware);
        for spot in 0..100 {
            whole.pass(1.0 + f64::from(spot) * 0.05);
        }
        let kept = whole.kept();
        assert!(
            (15..=26).contains(&kept.len()),
            "{kept:?}, on the GPU {hardware}"
        );
        assert!(kept.is_sorted() && kept.last() >= Some(&75), "{kept:?}");
        // For its keyframe's picture, then from there on.
        assert_eq!(whole.starts(), 2);
        // Back over them: none of the way to them, further off.
        whole.pass(2.5);
        assert_eq!(whole.kept(), kept);
    }
}

#[test]
fn a_spot_near_one_shown_has_that_picture_till_its_own_is_made() {
    let mut by_hand = ByHand::new("clip-one-key.mp4", 6.0, false);
    assert!(matches!(by_hand.showing(3.0), Previewed::Coming));
    by_hand.rest(3.02);
    by_hand.rest(3.3);
    // The nearest, before the spot or after it.
    for (time, nearest) in [(2.9, 75), (3.1, 75), (3.2, 82), (3.5, 82)] {
        match by_hand.showing_new(time) {
            Previewed::Near(near) => assert_eq!(frame(&near), nearest, "at {time}"),
            other => panic!("{other:?} at {time}"),
        }
    }
    // Further off, it's said to be far.
    for (time, nearest) in [(0.5, 0), (2.6, 75), (3.7, 82), (5.9, 82)] {
        match by_hand.showing_new(time) {
            Previewed::Far(far) => assert_eq!(frame(&far), nearest, "at {time}"),
            other => panic!("{other:?} at {time}"),
        }
    }
    // But nearer than its keyframe, as the thread finds: none is made of
    // that.
    let made = by_hand.kept();
    for (time, key, stands_in) in [(5.9, 0.0, true), (5.9, 5.0, false)] {
        let asked = by_hand.asked(time);
        assert!(matches!(by_hand.showing(time), Previewed::Far(_)));
        assert_eq!(by_hand.previewer.line.stands_in(asked, key), stands_in);
        let near = matches!(by_hand.showing(time), Previewed::Near(near) if frame(&near) == 82);
        assert_eq!(near, stands_in, "{time}, its keyframe at {key}");
    }
    assert_eq!(by_hand.kept(), made);
}

#[test]
fn a_spot_ahead_with_the_same_keyframe_is_decoded_on_to_and_any_other_afresh() {
    // One keyframe: just ahead, far ahead, and past ones left on the way.
    let mut whole = ByHand::new("clip-one-key.mp4", 6.0, false);
    assert_eq!(frame(&whole.rest(1.02)), 25);
    assert_eq!(frame(&whole.rest(1.1)), 27);
    assert_eq!(frame(&whole.rest(3.5)), 87);
    whole.pass(4.5);
    whole.pass(5.0);
    assert_eq!(frame(&whole.rest(5.42)), 135);
    assert_eq!(whole.starts(), 1);
    // Behind, and back at the frame shown last.
    assert_eq!(frame(&whole.rest(1.02)), 25);
    assert_eq!(whole.starts(), 2);
    assert_eq!(frame(&whole.rest(1.02)), 25);
    assert_eq!(whole.starts(), 3);
    // Behind a spot left, though past what's decoded: not every frame
    // before that is.
    whole.pass(4.5);
    assert_eq!(whole.starts(), 3);
    assert_eq!(frame(&whole.rest(4.0)), 100);
    assert_eq!(whole.starts(), 4);

    // A keyframe a second: on from a nearer one.
    let mut keyed = ByHand::new("clip-no-duration.mkv", 12.0, false);
    assert_eq!(frame(&keyed.rest(3.1)), 77);
    assert_eq!(frame(&keyed.rest(3.9)), 97);
    assert_eq!(keyed.starts(), 1);
    assert_eq!(frame(&keyed.rest(4.9)), 122);
    assert_eq!(keyed.starts(), 2);
}

/// Ask for `time` till its keyframe's picture shows, its own decoding.
fn decoding(previewing: &Previewing, time: f64) {
    until(|| matches!(previewing.at(time), Previewed::Near(_)));
}

/// The frame shown at `time` once it's settled, `clock` stepped on by
/// `each` whenever the thread takes that over a packet (`Previewing::slow`).
fn stepped_exact(previewing: &Previewing, clock: &Time, each: Duration, time: f64) -> Thumbnail {
    let mut last = Previewed::Coming;
    until(|| {
        if previewing.taking() {
            clock.step(each);
        }
        last = previewing.at(time);
        is_settled(&last)
    });
    match last {
        Previewed::Exact(thumbnail) => thumbnail,
        other => panic!("no picture at {time}: {other:?}"),
    }
}

#[test]
fn a_spot_asked_for_while_one_decodes_shows_its_own_frame() {
    // Decoded slowly, on a time the test steps.
    let clock = Time::stepped(Instant::now());
    let path = fixture("clip-one-key.mp4");
    let previewing = previewing_with(&path, 6.0, false, (IDLE, clock.clone()));
    let each = Duration::from_millis(20);
    previewing.slow(each);
    let exact = |time| stepped_exact(&previewing, &clock, each, time);
    assert!(!previewing.taking(), "not asked yet");
    // Ahead: decoded on to, each packet waiting for the test to step its
    // time.
    decoding(&previewing, 2.9);
    until(|| previewing.taking());
    assert_eq!(frame(&exact(4.42)), 110);
    assert_eq!(previewing.starts(), 1);
    // Behind where it's going.
    decoding(&previewing, 5.9);
    until(|| previewing.taking());
    assert_eq!(frame(&exact(5.5)), 137);
    assert_eq!(previewing.starts(), 2);
}

#[test]
fn a_picture_shown_again_shows_at_once() {
    let previewing = previewing("clip.mp4", 2.0, false);
    exact(&previewing, 0.5);
    exact(&previewing, 1.5);
    let starts = previewing.starts();
    // Within the frame shown, as it shows there.
    for time in [0.5, 0.49, 1.51] {
        assert!(
            matches!(previewing.at(time), Previewed::Exact(_)),
            "at {time}"
        );
    }
    assert_eq!(previewing.starts(), starts);
    // Those of its two keyframes too.
    assert_eq!(previewing.kept(), 4);
}

/// How a picture of a frame of 25 a second of `stream` was made, with
/// `tone`.
fn made(stream: usize, tone: Tone) -> Made {
    Made {
        stream,
        colors: None,
        tone,
        duration: 0.04,
    }
}

/// A picture `width` by `height`, as kept, of the frame at `time`.
fn picture(width: u32, height: u32, time: f64) -> Thumbnail {
    let buffer = image::RgbaImage::new(width, height);
    Thumbnail {
        image: Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])),
        time,
    }
}

#[test]
fn pictures_are_kept_within_a_bound_the_least_lately_shown_going_first() {
    let mut kept = Kept::default();
    let own = Tone::Auto;
    // Eight of 4 MiB fill it.
    for frame in 0..8 {
        kept.keep(made(0, own), picture(1024, 1024, f64::from(frame) * 0.04));
    }
    assert_eq!((kept.pictures.len(), kept.bytes), (8, KEPT_BYTES));
    // Shown again, the first is the latest.
    assert!(kept.find(0, own, 0.01).is_some());
    kept.keep(made(0, own), picture(1024, 1024, 0.32));
    let times: Vec<_> = (kept.pictures.iter()).map(|k| k.thumbnail.time).collect();
    assert_eq!(times.len(), 8);
    assert!(!times.contains(&0.04), "the least lately shown goes");
    assert_eq!(times.last(), Some(&0.32));
    // One kept again is kept once, no other going for it.
    kept.keep(made(0, own), picture(1024, 1024, 0.32));
    assert_eq!((kept.pictures.len(), kept.bytes), (8, KEPT_BYTES));
    let times: Vec<_> = (kept.pictures.iter()).map(|k| k.thumbnail.time).collect();
    assert_eq!(times.iter().filter(|&&time| time == 0.32).count(), 1);
    assert!(times.contains(&0.08), "{times:?}");
    // Found for its stream and tone, within its frame alone.
    assert!(kept.find(0, own, 0.32).is_some());
    assert!(kept.find(0, own, 0.3599).is_some());
    assert!(kept.find(0, own, 0.36).is_none());
    assert!(kept.find(0, own, 0.05).is_none(), "let go of");
    assert!(kept.find(1, own, 0.32).is_none());
    assert!(
        kept.find(0, Tone::Curve(ToneCurve::default()), 0.32)
            .is_none()
    );
    kept.clear();
    assert_eq!((kept.pictures.len(), kept.bytes), (0, 0));
}

#[test]
fn the_nearest_picture_kept_is_of_the_same_stream_and_tone() {
    let mut kept = Kept::default();
    let (own, other) = (Tone::Auto, Tone::Curve(ToneCurve::default()));
    assert!(kept.nearest(0, own, 1.0).is_none());
    for (stream, tone, time) in [(0, own, 1.0), (0, own, 3.0), (1, own, 2.0), (0, other, 2.1)] {
        kept.keep(made(stream, tone), picture(2, 2, time));
    }
    let nearest = |stream, tone, time| kept.nearest(stream, tone, time).map(|near| near.time);
    assert_eq!(nearest(0, own, 0.0), Some(1.0));
    assert_eq!(nearest(0, own, 1.9), Some(1.0));
    assert_eq!(nearest(0, own, 2.1), Some(3.0));
    assert_eq!(nearest(0, own, 9.0), Some(3.0));
    assert_eq!(nearest(1, own, 9.0), Some(2.0));
    assert_eq!(nearest(0, other, 9.0), Some(2.1));
    assert_eq!(nearest(1, other, 2.0), None);
}

#[test]
fn a_spot_that_wont_decode_shows_no_picture() {
    // Its second keyframe on written over.
    let path = damaged("clip.mp4", 1.0);
    for hardware in [false, true] {
        let previewing = previewing_with(&path, 2.0, hardware, (IDLE, Time::System));
        assert_eq!(frame(&exact(&previewing, 0.5)), 12);
        for time in [1.5, 1.02, 1.97] {
            assert!(
                matches!(settled(&previewing, time), Previewed::Nothing),
                "at {time}, hardware {hardware}"
            );
        }
        // Not the one before it shown there, nor what's damaged kept.
        assert_eq!(frame(&exact(&previewing, 0.9)), 22);
        // Its keyframe's, and the two shown.
        assert_eq!(previewing.kept(), 3);
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_spot_whose_frame_and_the_next_wont_decode_shows_no_later_one() {
    // Frames 12 to 14 written over, those after decoding from 11.
    let path = damaged_within("clip.mp4", 0.47..0.59);
    let previewing = previewing_with(&path, 2.0, false, (IDLE, Time::System));
    let shown = settled(&previewing, 0.5);
    assert!(matches!(shown, Previewed::Nothing), "{shown:?}");
    assert_eq!(frame(&exact(&previewing, 0.62)), 15);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_spot_that_wont_decode_is_given_up_on_a_second_past_it() {
    // Its one keyframe at 0, from halfway on.
    let path = damaged("clip-one-key.mp4", 3.0);
    let previewing = previewing_with(&path, 6.0, false, (IDLE, Time::System));
    assert!(matches!(settled(&previewing, 3.5), Previewed::Nothing));
    let furthest = previewing.furthest();
    assert!((4.5..4.7).contains(&furthest), "read to {furthest}");
    std::fs::remove_file(path).unwrap();
}

#[test]
fn idle_it_lets_go_of_its_decoder_then_of_its_pictures_and_thread() {
    let idle = Idle {
        decoder: Duration::from_millis(200),
        pictures: Duration::from_millis(800),
    };
    let time = Time::stepped(Instant::now());
    let path = fixture("clip.mp4");
    let previewing = previewing_with(&path, 2.0, false, (idle, time.clone()));
    assert!(!previewing.is_running(), "not till asked");
    exact(&previewing, 0.5);
    assert!(previewing.holds_decoder() && previewing.is_running());
    assert!(!previewing.taking(), "not slowed");
    time.step(idle.decoder);
    until(|| !previewing.holds_decoder());
    assert!(previewing.is_running() && previewing.kept() == 2);
    // Shown again from what's kept, without its decoder.
    assert!(matches!(previewing.at(0.5), Previewed::Exact(_)));
    assert!(!previewing.holds_decoder());
    time.step(idle.pictures);
    until(|| !previewing.is_running());
    assert_eq!(previewing.kept(), 0, "let go of as that is heard");
    // Asked again, it starts again.
    assert_eq!(frame(&exact(&previewing, 0.5)), 12);
    // Asked again and again, it holds on.
    for _ in 0..12 {
        time.step(Duration::from_millis(50));
        exact(&previewing, 0.5);
    }
    assert!(previewing.holds_decoder());
    assert!(previewing.is_running() && previewing.kept() == 2);
}

/// A spot asked for once its thread found nothing more to do, but didn't
/// say yet that it ended, shows: by a thread started for it as that one
/// ends, with a decoder of its own.
#[test]
fn a_spot_asked_for_as_its_thread_ends_shows() {
    let time = Time::stepped(Instant::now());
    let path = fixture("clip.mp4");
    let previewing = previewing_with(&path, 2.0, false, (IDLE, time.clone()));
    let gate = Arc::new(Gate::default());
    previewing.hold_its_end(&gate);
    exact(&previewing, 0.5);
    time.step(IDLE.pictures);
    gate.wait_reached(1);
    assert!(previewing.is_running(), "till it says it ended");
    assert!(!is_settled(&previewing.at(1.5)), "none makes it now");
    gate.open();
    // Heard as its windows are nudged, and not asked for again meanwhile,
    // which would start one too.
    until(|| {
        previewing.hear();
        match previewing.shown().last() {
            Some((_, Previewed::Exact(exact))) => frame(exact) == 37,
            _ => false,
        }
    });
    assert!(previewing.is_running() && previewing.holds_decoder());
    assert_eq!(gate.reached(), 1, "the one started since goes on");
}

/// Let go of as its thread ends, a spot asked for before that starts none.
#[test]
fn let_go_of_as_its_thread_ends_none_is_started_after_it() {
    let time = Time::stepped(Instant::now());
    let path = fixture("clip.mp4");
    let previewing = previewing_with(&path, 2.0, false, (IDLE, time.clone()));
    let gate = Arc::new(Gate::default());
    previewing.hold_its_end(&gate);
    exact(&previewing, 0.5);
    time.step(IDLE.pictures);
    gate.wait_reached(1);
    assert!(!is_settled(&previewing.at(1.5)), "none makes it now");
    let previewing = previewing.let_go();
    gate.open();
    until(|| !previewing.is_running());
    assert!(!previewing.holds_decoder());
    assert_eq!(gate.reached(), 1);
}

/// Nothing shows for a spot its thread panics over, and the next spot has
/// a thread and a decoder again.
#[test]
fn a_panic_over_a_spot_shows_nothing_for_it_alone() {
    let previewing = previewing("clip.mp4", 2.0, false);
    previewing.panic_once();
    let shown = settled(&previewing, 0.5);
    assert!(matches!(shown, Previewed::Nothing), "{shown:?}");
    assert!(!previewing.is_running() && !previewing.holds_decoder());
    assert_eq!(frame(&exact(&previewing, 1.5)), 37);
}

/// With no decoder for another stream, the one for the stream before is
/// let go of all the same, and is said to be.
#[test]
fn a_stream_with_nothing_to_decode_leaves_no_decoder_open() {
    let mut previewing = previewing("clip.mp4", 2.0, false);
    exact(&previewing, 0.5);
    assert!(previewing.holds_decoder());
    previewing.of.stream = 9;
    let none = previewing;
    let shown = settled(&none, 0.5);
    assert!(matches!(shown, Previewed::Nothing), "{shown:?}");
    assert!(!none.holds_decoder());
}

#[test]
fn let_go_of_it_stops_and_lets_go_of_its_decoder() {
    let previewing = previewing("clip-one-key.mp4", 6.0, false);
    exact(&previewing, 1.0);
    // While decoding, too.
    previewing.at(5.9);
    let previewing = previewing.let_go();
    until(|| !previewing.is_running() && !previewing.holds_decoder());
}

/// A cache open for the pick 7 of `clip.mp4`'s video, keeping a picture
/// 800 by 400 of the frame at 0.48 s, a frame of 25 a second.
fn keeping_one() -> Arc<FrameCache> {
    use crate::frame_cache::tests::made;
    use crate::frame_cache::{Decoded, Keeper};
    let cache = Arc::new(FrameCache::new(32 << 20));
    cache.open_for(1, made(7));
    let pixels = image::RgbaImage::new(800, 400);
    let picture = Picture::Image(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])));
    let decoded = Decoded {
        pts: 0.48,
        timestamp: Some(12),
        picture,
        duration: 0.04,
        after: None,
    };
    let keeper = Keeper {
        taker: 1,
        seek: 1,
        around: 0.48,
        playing: false,
    };
    assert!(cache.keep(made(7), decoded, keeper));
    cache
}

/// Previews of `clip.mp4` looking in `cache` first, as the player's pick
/// `pick` of its video, letting go of what they hold as `idling` says.
fn previewing_kept(cache: &Arc<FrameCache>, pick: u64, idling: (Idle, Time)) -> Previewing {
    let source = Source::File(fixture("clip.mp4"));
    let nudge = Nudge::default();
    let preview = Preview::idling(source, options(false), idling, Some(cache), nudge);
    Previewing::of(preview, 0, pick, 2.0)
}

#[test]
fn a_frame_the_cache_keeps_shows_scaled_down_without_decoding_one() {
    let cache = keeping_one();
    let previewing = previewing_kept(&cache, 7, (IDLE, Time::System));
    let thumbnail = exact(&previewing, 0.5);
    assert_eq!(frame(&thumbnail), 12);
    assert_eq!(size(&thumbnail.image), (384, 192), "within its long side");
    assert_eq!((previewing.cached(), previewing.starts()), (1, 0));
    assert!(!previewing.holds_decoder(), "none opened");
}

#[test]
fn where_the_cache_keeps_none_it_decodes_its_own() {
    let cache = keeping_one();
    let previewing = previewing_kept(&cache, 7, (IDLE, Time::System));
    assert_eq!(frame(&exact(&previewing, 1.5)), 37);
    assert_eq!((previewing.cached(), previewing.starts()), (0, 1));
    // Nor another pick's, the track picked again.
    let another = previewing_kept(&cache, 8, (IDLE, Time::System));
    assert_eq!(frame(&exact(&another, 0.5)), 12);
    assert_eq!((another.cached(), another.starts()), (0, 1));
}

#[test]
fn looking_in_the_cache_it_keeps_its_pictures_till_let_go_of() {
    let idle = Idle {
        decoder: Duration::from_millis(100),
        pictures: Duration::from_millis(300),
    };
    let time = Time::stepped(Instant::now());
    let cache = keeping_one();
    let previewing = previewing_kept(&cache, 7, (idle, time.clone()));
    exact(&previewing, 0.5);
    exact(&previewing, 1.5);
    time.step(idle.pictures);
    until(|| !previewing.is_running() && !previewing.holds_decoder());
    assert_eq!(previewing.kept(), 3, "kept past its idle");
    assert!(matches!(previewing.at(1.5), Previewed::Exact(_)), "at once");
}

/// A path with a zero in it, which no file has, nor can a thread's name.
#[test]
fn a_path_with_a_zero_in_it_has_nothing_to_preview() {
    let path = Path::new("/media/clip\0.mp4");
    let previewing = previewing_with(path, 1.0, false, (IDLE, Time::System));
    let shown = settled(&previewing, 0.5);
    assert!(matches!(shown, Previewed::Nothing), "{shown:?}");
}

/// Its windows are nudged as its thread lets go of its decoder, and as it
/// ends, so that a player that's paused hears of it, and lets go of its
/// pictures, with nothing asked for.
#[test]
fn a_nudge_says_that_its_thread_let_go_of_something() {
    let time = Time::stepped(Instant::now());
    let nudge = Nudge::default();
    let source = Source::File(fixture("clip.mp4"));
    let idling = (IDLE, time.clone());
    let preview = Preview::idling(source, options(false), idling, None, nudge.clone());
    let previewing = Previewing::of(preview, 0, 0, 2.0);
    exact(&previewing, 0.5);
    let activity = || {
        let preview = previewing.preview.borrow();
        (preview.orders.is_some(), preview.open)
    };
    assert_eq!(activity(), (true, true));
    for (idle, left) in [
        (IDLE.decoder, (true, false)),
        (IDLE.pictures, (false, false)),
    ] {
        let mut nudged = nudge.listen();
        time.step(idle);
        until(|| (&mut nudged).now_or_never().is_some());
        assert!(previewing.preview.borrow_mut().hear());
        assert_eq!(activity(), left);
    }
    assert_eq!(previewing.kept(), 0);
}

/// A picture made that the spot was asked for without counts as kept all the
/// same, and once: none is made further off than it.
#[test]
fn a_picture_on_its_way_counts_as_one_kept() {
    let mut by_hand = ByHand::new("clip-one-key.mp4", 6.0, false);
    let asked = by_hand.asked(3.0);
    let line = &mut by_hand.previewer.line;
    assert!(!line.has_no_further(asked, 0.0), "none is kept");
    let near = Previewed::Near(picture(2, 2, 2.0));
    line.show(asked.number, near, Some((0, None, 0.04)));
    assert!(line.has_no_further(asked, 0.0) && !line.has_no_further(asked, 2.5));
    let of_another = Asked {
        ask: Ask {
            stream: 1,
            ..asked.ask
        },
        ..asked
    };
    assert!(!line.has_no_further(of_another, 0.0), "of another stream");
    // Taken in as it's asked for again, it's the nearest of those kept.
    let asked = by_hand.asked(3.0);
    assert_eq!((asked.nearest, asked.taken), (Some(2.0), 1));
    let line = &by_hand.previewer.line;
    assert!(line.under_way.is_empty() && line.has_no_further(asked, 0.0));
}

/// Read as another color format, a spot has another picture, made anew, and
/// what was kept of it before is let go of.
#[test]
fn a_preview_is_read_as_the_colors_picked() {
    let mut previewing = previewing("clip.mp4", 2.0, false);
    let shown = |previewing: &Previewing| {
        let thumbnail = exact(previewing, 0.5);
        assert_eq!(frame(&thumbnail), 12);
        thumbnail.image.as_bytes(0).unwrap().to_vec()
    };
    let label = shown(&previewing);
    let kept = previewing.kept();
    let starts = previewing.starts();
    previewing.of.colors = Some(ColorFormat::Hdr10);
    let hdr10 = shown(&previewing);
    assert!(hdr10 != label, "tone mapped");
    assert_eq!(previewing.kept(), kept, "none of those before");
    assert!(previewing.starts() > starts);
    previewing.of.colors = Some(ColorFormat::HdrP3);
    assert!(shown(&previewing) != hdr10);
    previewing.of.colors = None;
    assert!(shown(&previewing) == label, "as labeled again");
}

/// A frame the player's cache keeps is of the colors it was read as: none
/// shows for a spot asked for in others.
#[test]
fn a_frame_kept_in_other_colors_is_not_the_preview() {
    let cache = keeping_one();
    let mut previewing = previewing_kept(&cache, 7, (IDLE, Time::System));
    previewing.of.colors = Some(ColorFormat::Hlg);
    assert_eq!(frame(&exact(&previewing, 0.5)), 12);
    assert_eq!((previewing.cached(), previewing.starts()), (0, 1));
}

/// A picture that comes after the video is read otherwise isn't kept.
#[test]
fn a_picture_made_in_other_colors_is_not_kept() {
    let mut kept = Kept::default();
    kept.keep(made(0, Tone::Auto), picture(2, 2, 1.0));
    kept.read_as(None);
    assert_eq!(kept.pictures.len(), 1, "as before");
    kept.read_as(Some(ColorFormat::Sdr));
    assert_eq!((kept.pictures.len(), kept.bytes), (0, 0));
    kept.keep(made(0, Tone::Auto), picture(2, 2, 1.0));
    assert!(kept.nearest(0, Tone::Auto, 1.0).is_none());
}
