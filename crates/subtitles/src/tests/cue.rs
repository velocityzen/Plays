use super::*;
use crate::ass::{Dialogue, Script};
use crate::sfnt::Face;
use crate::text::parse_plain;

fn cue(start: f64, end: Option<f64>) -> Cue {
    let content = CueContent {
        texts: parse_plain("x").into_iter().collect(),
        bitmaps: Vec::new(),
    };
    Cue::new(start, end, Some(Arc::new(content)))
}

#[test]
fn shows_cues_in_their_time() {
    let mut queue = CueQueue::default();
    queue.push(cue(1.0, Some(3.0)));
    queue.push(cue(2.0, Some(4.0)));
    assert_eq!(queue.showing(0.5).len(), 0);
    assert_eq!(queue.showing(1.5).len(), 1);
    assert_eq!(queue.showing(2.5).len(), 2);
    assert_eq!(queue.showing(3.5).len(), 1);
    assert_eq!(queue.showing(4.0).len(), 0);
    assert_eq!(queue.cues.len(), 2, "kept a while, to go back to");
    assert_eq!(queue.showing(4.0 + KEEP).len(), 0);
    assert!(queue.cues.is_empty());
}

/// Cues laid out are held, so one made after another is let go of isn't
/// taken for it where it is made in the same place.
#[test]
fn a_cue_laid_out_is_told_from_the_next_one() {
    let cue = || {
        Arc::new(CueContent {
            texts: Vec::new(),
            bitmaps: Vec::new(),
        })
    };
    let first = cue();
    let laid = vec![first.clone()];
    assert!(same_cues(&laid, std::slice::from_ref(&first)));
    drop(first);
    // Made as the first is let go of, as the next cue is.
    let next = cue();
    assert!(!same_cues(&laid, std::slice::from_ref(&next)));
    assert!(!same_cues(&laid, &[]));
    assert!(!same_cues(&laid, &[laid[0].clone(), next]));
}

#[test]
fn what_shows_is_handed_out_again_while_it_is_the_same() {
    let mut queue = CueQueue::default();
    queue.push(cue(1.0, Some(3.0)));
    let first = queue.showing(1.5);
    assert!(Arc::ptr_eq(&first, &queue.showing(2.0)));
    queue.push(cue(2.0, Some(4.0)));
    let both = queue.showing(2.5);
    assert_eq!(both.len(), 2);
    assert!(Arc::ptr_eq(&both[0], &first[0]), "the same cue, kept");
    let later = queue.showing(3.5);
    assert!(Arc::ptr_eq(&later[0], &both[1]) && later.len() == 1);
    let none = queue.showing(5.0);
    assert!(none.is_empty() && Arc::ptr_eq(&none, &queue.showing(5.5)));
}

#[test]
fn cues_a_long_way_ahead_are_forgotten_until_read_again() {
    let mut queue = CueQueue::default();
    queue.push(cue(KEEP + 10.0, Some(KEEP + 12.0)));
    assert_eq!(queue.showing(11.0).len(), 0);
    assert_eq!(queue.cues.len(), 1, "within a while of the playhead");
    assert_eq!(queue.showing(9.0).len(), 0);
    assert!(queue.cues.is_empty());
    assert_eq!(queue.showing(KEEP + 11.0).len(), 0);
}

#[test]
fn shows_cues_later_or_earlier_by_the_delay() {
    let mut queue = CueQueue::default();
    queue.push(cue(1.0, Some(3.0)));
    queue.timing.delay = 1.5;
    assert_eq!(queue.showing(2.0).len(), 0);
    assert_eq!(queue.showing(2.5).len(), 1);
    assert_eq!(queue.showing(4.4).len(), 1);
    assert_eq!(queue.showing(4.5).len(), 0);
    // Back earlier, it shows again: ended cues are kept a while.
    queue.timing.delay = -0.5;
    assert_eq!(queue.showing(0.4).len(), 0);
    assert_eq!(queue.showing(0.5).len(), 1);
    assert_eq!(queue.showing(2.5).len(), 0);
    // Clearing for another track keeps the delay.
    queue.clear();
    assert_eq!(queue.timing.delay, -0.5);
}

#[test]
fn shows_cues_timed_for_another_frame_rate_at_its_speed_then_the_delay() {
    let mut queue = CueQueue::default();
    queue.push(cue(100.0, Some(102.0)));
    // Timed for 25 frames a second, played at 23.976: later, and longer.
    queue.timing.set_speed(25.0 / (24000.0 / 1001.0));
    assert_eq!(queue.showing(104.0).len(), 0);
    assert_eq!(queue.showing(104.4).len(), 1);
    assert_eq!(queue.showing(106.3).len(), 1);
    assert_eq!(queue.showing(106.4).len(), 0);
    queue.timing.delay = -4.0;
    assert_eq!(queue.showing(100.2).len(), 0);
    assert_eq!(queue.showing(100.3).len(), 1);
    // As timed again, and none or less, or no number, taken as that.
    for speed in [1.0, 0.0, -1.0, f64::NAN, f64::INFINITY] {
        queue.timing.set_speed(speed);
        assert_eq!(queue.timing.speed, 1.0, "{speed}");
    }
    queue.clear();
    queue.timing.set_speed(0.5);
    queue.clear();
    assert_eq!(
        queue.timing.speed, 0.5,
        "clearing for another track keeps it"
    );
}

#[test]
fn open_cues_end_at_the_next_one() {
    let mut queue = CueQueue::default();
    queue.push(cue(1.0, None));
    assert_eq!(queue.showing(100.0).len(), 1);
    queue.clear();
    queue.push(cue(1.0, None));
    queue.push(cue(5.0, None));
    let first = queue.showing(2.0);
    assert_eq!(first.len(), 1);
    let second = queue.showing(5.0);
    assert_eq!(second.len(), 1);
    assert!(!Arc::ptr_eq(&first[0], &second[0]));
    // A cue with nothing in it clears the screen.
    queue.push(Cue::new(6.0, None, None));
    assert_eq!(queue.showing(5.5).len(), 1);
    assert_eq!(queue.showing(6.0).len(), 0);
}

#[test]
fn a_cue_decoded_again_is_kept_once() {
    let mut queue = CueQueue::default();
    queue.push(cue(1.0, Some(3.0)));
    queue.push(cue(1.0, Some(3.0)));
    assert_eq!(queue.showing(2.0).len(), 1);
    // Something else starting then is another cue.
    let content = CueContent {
        texts: parse_plain("y").into_iter().collect(),
        bitmaps: Vec::new(),
    };
    queue.push(Cue::new(1.0, Some(3.0), Some(Arc::new(content))));
    assert_eq!(queue.showing(2.0).len(), 2);
    // Among others, it's the one that takes the end it has now.
    let mut queue = CueQueue::default();
    queue.push(cue(0.5, Some(1.5)));
    queue.push(cue(1.0, Some(2.0)));
    queue.push(cue(1.0, Some(3.0)));
    assert_eq!(queue.showing(1.2).len(), 2);
    assert_eq!(queue.showing(1.7).len(), 1);
    assert_eq!(queue.showing(2.5).len(), 1);
}

/// A line of a script, its ReadOrder `order` if it has one, from `start`
/// for 2s.
fn numbered(order: Option<i32>, words: &str, start: f64) -> Cue {
    let script = Script::parse("");
    let source = match order {
        Some(order) => format!("{order},0,Default,,0,0,0,,{words}"),
        None => format!("Dialogue: 0,0:00:00.00,0:00:02.00,Default,,0,0,0,,{words}"),
    };
    let line = Dialogue::parse(&source);
    let content = CueContent {
        texts: ass::parse(line.text, Some((&script, &line)))
            .into_iter()
            .collect(),
        bitmaps: Vec::new(),
    };
    Cue::new(start, Some(start + 2.0), Some(Arc::new(content)))
}

#[test]
fn a_line_with_a_read_order_known_is_shown_once() {
    let mut queue = CueQueue::default();
    queue.push(numbered(Some(1), "Hi", 1.0));
    // Another with its ReadOrder, at another time or with other words, is
    // the same line, as libass has it.
    queue.push(numbered(Some(1), "Hi", 2.0));
    queue.push(numbered(Some(1), "Other", 1.0));
    assert_eq!(queue.showing(2.5).len(), 1);
    assert_eq!(queue.showing(3.5).len(), 0);
    // Another ReadOrder is another line.
    queue.push(numbered(Some(2), "Hi", 2.0));
    assert_eq!(queue.showing(2.5).len(), 2);
    // Decoded again, it's kept once, with the end it has now.
    let mut again = numbered(Some(1), "Hi", 1.0);
    again.end = Some(4.0);
    queue.push(again);
    assert_eq!(queue.showing(3.5).len(), 2);
    // Forgotten with its cue, it's read again.
    queue.prune(4.0 + KEEP);
    queue.push(numbered(Some(1), "Hi", 70.0));
    assert_eq!(queue.showing(71.0).len(), 1);
    // Lines without ReadOrders, or a script, are told apart by their words
    // and times alone.
    let mut queue = CueQueue::default();
    for start in [1.0, 2.0] {
        queue.push(numbered(None, "Hi", start));
        queue.push(cue(start, Some(start + 2.0)));
    }
    assert_eq!(queue.showing(2.5).len(), 4);
}

#[test]
fn a_read_order_is_known_while_any_line_kept_has_it() {
    let mut queue = CueQueue::default();
    queue.push(numbered(Some(1), "Hi", 1.0));
    // With words besides, it's not only lines kept.
    let mut besides = numbered(Some(1), "Hi", 30.0);
    let content = besides.content.take().unwrap();
    let texts = content.texts.iter().cloned().chain(parse_plain("x"));
    let content = CueContent {
        texts: texts.collect(),
        bitmaps: Vec::new(),
    };
    besides.content = Some(Arc::new(content));
    queue.push(besides);
    assert_eq!(queue.cues.len(), 2);
    // The first forgotten, the other line kept has its ReadOrder still.
    queue.prune(3.0 + KEEP + 1.0);
    assert_eq!(queue.cues.len(), 1);
    queue.push(numbered(Some(1), "Hi", 40.0));
    assert_eq!(queue.cues.len(), 1, "shown again");
    // Forgotten with every line, for another track, it's read again.
    queue.clear();
    queue.push(numbered(Some(1), "Hi", 40.0));
    assert_eq!(queue.cues.len(), 1);
}

#[test]
fn cues_starting_together_show_in_the_order_they_were_read() {
    let said = |text: &str| {
        let content = CueContent {
            texts: parse_plain(text).into_iter().collect(),
            bitmaps: Vec::new(),
        };
        Cue::new(1.0, None, Some(Arc::new(content)))
    };
    let mut queue = CueQueue::default();
    for text in ["a", "b", "c"] {
        queue.push(said(text));
    }
    let shown: Vec<_> = queue
        .showing(2.0)
        .iter()
        .map(|cue| cue.texts[0].text.clone())
        .collect();
    assert_eq!(shown, ["a", "b", "c"]);
}

#[test]
fn bitmaps_in_one_place_but_of_other_sizes_or_fits_are_other_cues() {
    let picture = |width: u32, fitted: Option<f32>| {
        let image = Image::from_bgra(width, 1, vec![255; width as usize * 4]).unwrap();
        let content = CueContent {
            texts: Vec::new(),
            bitmaps: vec![Bitmap {
                image,
                rect: [0.1, 0.8, 0.5, 0.1],
                fitted,
            }],
        };
        Cue::new(1.0, Some(3.0), Some(Arc::new(content)))
    };
    let mut queue = CueQueue::default();
    queue.push(picture(2, None));
    queue.push(picture(2, None));
    assert_eq!(queue.showing(2.0).len(), 1);
    queue.push(picture(3, None));
    assert_eq!(queue.showing(2.0).len(), 2);
    queue.push(picture(3, Some(16.0 / 9.0)));
    assert_eq!(queue.showing(2.0).len(), 3);
}

#[test]
fn a_fitted_bitmap_goes_across_its_canvas_fitted_to_the_pictures_height() {
    let stretched = Bitmap {
        image: Image::from_bgra(1, 1, vec![255; 4]).unwrap(),
        rect: [0.25, 0.8, 0.5, 0.1],
        fitted: None,
    };
    assert_eq!(stretched.rect_on(2.4), [0.25, 0.8, 0.5, 0.1]);
    // A 16:9 canvas on a 2.4:1 picture is 0.74 of its width, from 0.13.
    let fitted = Bitmap {
        fitted: Some(16.0 / 9.0),
        ..stretched
    };
    let placed = fitted.rect_on(2.4);
    let expected = [0.12963 + 0.25 * 0.74074, 0.8, 0.5 * 0.74074, 0.1];
    assert!(
        placed
            .iter()
            .zip(expected)
            .all(|(a, b)| (a - b).abs() < 1e-4),
        "{placed:?}"
    );
    // On a picture of its own shape, where the stream puts it.
    assert_eq!(fitted.rect_on(16.0 / 9.0), [0.25, 0.8, 0.5, 0.1]);
}

#[test]
fn open_cues_go_on_only_as_far_as_the_playhead_saw() {
    let mut queue = CueQueue::default();
    queue.push(cue(5.0, None));
    // Seeked to where it was, it goes on.
    queue.seeked(5.5, 5.5);
    assert_eq!(queue.showing(5.5).len(), 1);
    // Back a frame from 6: still showing, and from where it started.
    queue.seeked(6.0, 5.96);
    assert_eq!(queue.showing(5.96).len(), 1);
    assert_eq!(queue.showing(5.0).len(), 1);
    // Read again from before it started, it is still one cue.
    queue.push(cue(5.0, None));
    assert_eq!(queue.showing(5.5).len(), 1);
    // Past where it was seen, it isn't known to show, so it doesn't.
    queue.seeked(6.0, 20.0);
    assert_eq!(queue.showing(20.0).len(), 0);
    assert_eq!(queue.showing(5.5).len(), 1);
}

/// A line of a script with no header of its own, as a cue from 1s to 5s.
fn karaoke(source: &str) -> Cue {
    lines(&[source])
}

/// Lines of a script with no header of its own, as a cue from 1s to 5s.
fn lines(sources: &[&str]) -> Cue {
    let script = Script::parse("");
    let texts = sources
        .iter()
        .map(|source| {
            let line = Dialogue::parse(source);
            ass::parse(line.text, Some((&script, &line))).unwrap()
        })
        .collect();
    let content = CueContent {
        texts,
        bitmaps: Vec::new(),
    };
    Cue::new(1.0, Some(5.0), Some(Arc::new(content)))
}

/// The fill and outline of each part of the cue showing at `time`.
fn colors(queue: &mut CueQueue, time: f64) -> Vec<(u32, u32)> {
    queue.showing(time)[0].texts[0]
        .spans
        .iter()
        .map(|span| {
            let look = span.look.unwrap();
            (look.fill, look.outline)
        })
        .collect()
}

#[test]
fn karaoke_is_sung_as_its_cue_plays() {
    let mut queue = CueQueue::default();
    queue.push(karaoke(r"0,0,Default,,0,0,0,,{\k50}Ka{\ko100}ra"));
    let (white, cyan, black) = (0xffff_ffff, 0x00ff_ffff, 0x0000_00ff);
    // Not yet sung, in the secondary color; a `\ko` syllable without
    // its outline till then.
    assert_eq!(colors(&mut queue, 1.2), [(white, black), (cyan, 0)]);
    let first = queue.showing(1.2);
    let again = queue.showing(1.4);
    assert!(Arc::ptr_eq(&first[0], &again[0]), "the same till the next");
    assert_eq!(colors(&mut queue, 1.5), [(white, black), (white, black)]);
    assert!(!Arc::ptr_eq(&first[0], &queue.showing(1.5)[0]));
    assert!(
        queue.showing(1.5)[0].texts[0].spans.iter().all(|span| span
            .look
            .unwrap()
            .syllable()
            .is_none()),
        "as it shows, it's sung or not"
    );
    // Later by the delay too.
    queue.timing.delay = 1.0;
    assert_eq!(colors(&mut queue, 2.2), [(white, black), (cyan, 0)]);
}

/// How each part of the cue showing at `time` is part way through its
/// karaoke syllable, if it is.
fn singing(queue: &mut CueQueue, time: f64) -> Vec<Option<Singing>> {
    queue.showing(time)[0].texts[0]
        .spans
        .iter()
        .map(|span| span.look.unwrap().singing())
        .collect()
}

#[test]
fn a_sweep_is_sung_as_far_as_it_has_gone() {
    let mut queue = CueQueue::default();
    queue.push(karaoke(r"0,0,Default,,0,0,0,,{\kf100}Ka{\k100}ra"));
    let sung = |part| {
        Some(Singing {
            part,
            outlined: true,
        })
    };
    // A quarter of a second into its second, a quarter of it.
    assert_eq!(singing(&mut queue, 1.25), [sung(0.25), None]);
    // Shown again each millisecond it sweeps, the same within one.
    let first = queue.showing(1.25);
    assert!(Arc::ptr_eq(&first[0], &queue.showing(1.2504)[0]));
    assert!(!Arc::ptr_eq(&first[0], &queue.showing(1.26)[0]));
    // A `\k` syllable all at once, the same till it's over.
    assert_eq!(singing(&mut queue, 2.5), [None, sung(1.0)]);
    let at_once = queue.showing(2.5);
    assert!(Arc::ptr_eq(&at_once[0], &queue.showing(2.9)[0]));
    assert_eq!(singing(&mut queue, 3.0), [None, None]);
    assert!(!Arc::ptr_eq(&at_once[0], &queue.showing(3.0)[0]));
    // Worked out again each millisecond only while one sweeps.
    let moment = |queue: &mut CueQueue, time| {
        queue.showing(time);
        queue.cues[0].shown.as_ref().unwrap().0.0
    };
    assert_eq!(moment(&mut queue, 1.5), Some(500));
    assert_eq!(moment(&mut queue, 2.5), None);
    // One that starts after the one before ends, as it starts.
    let mut queue = CueQueue::default();
    queue.push(karaoke(r"0,0,Default,,0,0,0,,{\kt10\k100}Ka"));
    assert_eq!(singing(&mut queue, 1.05), [None]);
    assert_eq!(singing(&mut queue, 1.15), [sung(1.0)]);
}

#[test]
fn a_cue_without_karaoke_shows_as_it_was_decoded() {
    let mut queue = CueQueue::default();
    let cue = karaoke(r"0,0,Default,,0,0,0,,{\c&H0000FF&}Plain");
    let content = cue.content.clone().unwrap();
    queue.push(cue);
    assert!(Arc::ptr_eq(&queue.showing(2.0)[0], &content));
}

/// Where the cue showing at `time` puts its last line.
fn position(queue: &mut CueQueue, time: f64) -> Option<(f32, f32)> {
    let showing = queue.showing(time);
    showing[0].texts.last()?.styled.as_ref()?.position
}

#[test]
fn a_line_that_moves_is_read_again_as_its_cue_plays() {
    let mut queue = CueQueue::default();
    queue.push(lines(&[
        r"0,0,Default,,0,0,0,,{\pos(1,2)}still",
        r"0,0,Default,,0,0,0,,{\move(0,0,400,0)}x",
    ]));
    let still = &queue.showing(3.0)[0].texts[0];
    assert_eq!(still.text, "still", "lines that don't move go along");
    // Over the 4 seconds it shows.
    assert_eq!(position(&mut queue, 1.0), Some((0.0, 0.0)));
    assert_eq!(position(&mut queue, 3.0), Some((200.0, 0.0)));
    assert_eq!(position(&mut queue, 4.5), Some((350.0, 0.0)));
    let first = queue.showing(3.0);
    let again = queue.showing(3.0004);
    assert!(
        Arc::ptr_eq(&first[0], &again[0]),
        "the same within a millisecond"
    );
    assert!(!Arc::ptr_eq(&first[0], &queue.showing(3.5)[0]));

    // Once it's there, it shows as it did.
    let mut queue = CueQueue::default();
    queue.push(karaoke(r"0,0,Default,,0,0,0,,{\move(0,0,400,0,0,1000)}x"));
    let there = queue.showing(2.5);
    assert!(Arc::ptr_eq(&there[0], &queue.showing(3.5)[0]));
    assert_eq!(position(&mut queue, 3.5), Some((400.0, 0.0)));
}

#[test]
fn a_line_fades_as_its_karaoke_is_sung() {
    let mut queue = CueQueue::default();
    queue.push(karaoke(
        r"0,0,Default,,0,0,0,,{\fad(1000,0)\k100}Ka{\k100}ra",
    ));
    // Halfway in, the first syllable sung and the second not.
    assert_eq!(
        colors(&mut queue, 1.5),
        [(0xffff_ff80, 0x0000_0080), (0x00ff_ff80, 0x0000_0080)]
    );
}

/// How far a banner of `delay` and `layout` has moved its line `since`
/// milliseconds in, in a script 640 across, of a video `video` across.
fn shift(delay: i32, layout: Option<f32>, video: Option<f32>, since: i64) -> f32 {
    let scroll = Scroll {
        direction: ScrollDirection::Left,
        between: [0.0; 2],
        delay,
        layout,
        since,
    };
    scroll.shift(640.0, video)
}

#[test]
fn a_scroll_moves_a_unit_each_delay_in_whole_pixels_of_its_layout() {
    assert_eq!(shift(10, None, None, 1000), 100.0);
    assert_eq!(shift(10, None, None, 15), 1.5);
    assert_eq!(shift(10, None, None, 0), 0.0);
    // A millisecond at least.
    assert_eq!(shift(0, None, None, 1000), 1000.0);
    assert_eq!(shift(-5, None, None, 1000), 1000.0);
    // In whole pixels of its layout: 5 is 2 of 1280's, 4 milliseconds a
    // unit; and 10 of 320's.
    assert_eq!(shift(5, Some(1280.0), None, 1000), 250.0);
    assert_eq!(shift(1, Some(1280.0), None, 1000), 500.0);
    assert_eq!(shift(5, Some(320.0), None, 1000), 200.0);
    assert_eq!(shift(5, Some(960.0), None, 1350), 300.0);
    // The video's pixels if the script has no layout, its own otherwise.
    assert_eq!(shift(5, None, Some(1280.0), 1000), 250.0);
    assert_eq!(shift(5, Some(320.0), Some(1280.0), 1000), 200.0);
    // As far as a delay goes.
    let most = (1000.0 / (f64::from(i32::MAX) * 0.5)) as f32;
    assert_eq!(shift(i32::MAX, Some(320.0), None, 1000), most);
}

#[test]
fn fonts_are_taken_once_their_own_then_their_files() {
    let file = Fonts::new(vec![vec![1], vec![2]], None);
    let own = Fonts::new(vec![vec![3]], file.clone()).unwrap();
    assert_eq!(own.take(), [vec![3], vec![1], vec![2]]);
    assert!(own.take().is_empty());
    // The file's taken by another track first are its no longer.
    let file = Fonts::new(vec![vec![1]], None);
    let own = Fonts::new(vec![vec![3]], file.clone()).unwrap();
    assert_eq!(file.as_ref().unwrap().take(), [vec![1]]);
    assert_eq!(own.take(), [vec![3]]);
    // None of its own are just its file's.
    let file = Fonts::new(vec![vec![1]], None);
    let own = Fonts::new(Vec::new(), file.clone()).unwrap();
    assert!(Arc::ptr_eq(&own, file.as_ref().unwrap()));
    assert!(Fonts::new(Vec::new(), None).is_none());
    assert_eq!(*own, *own);
    let other = Fonts::new(vec![vec![1]], None).unwrap();
    assert_ne!(*own, *other);
    assert_eq!(format!("{other:?}"), "Fonts { pending: 1, then: None }");
}

/// The font file `name` among macOS's, if this machine has it.
fn macs_font(name: &str) -> Option<Vec<u8>> {
    let path = format!("/System/Library/Fonts/Supplemental/{name}");
    let bytes = std::fs::read(&path).ok();
    if bytes.is_none() {
        test_skipped::skip(test_skipped::Need::Fonts, &format!("no {path} here"));
    }
    bytes
}

/// What `name` is prefixed with, as `fonts` find it.
fn prefix_of<'a>(fonts: &'a Fonts, name: &str) -> &'a str {
    let found = fonts.named(name).unwrap();
    &found[..found.len() - name.len()]
}

#[test]
fn fonts_are_found_by_their_names_prefixed_their_own_then_their_files() {
    let (Some(verdana), Some(georgia)) = (macs_font("Verdana.ttf"), macs_font("Georgia.ttf"))
    else {
        return;
    };
    let file = Fonts::new(vec![georgia], None);
    let own = Fonts::new(vec![verdana], file.clone()).unwrap();
    let (prefix, files) = (prefix_of(&own, "Verdana"), prefix_of(&own, "Georgia"));
    assert_eq!(prefix.len(), 17, "{prefix}");
    assert_ne!(prefix, files, "each family its own");
    // In any case, as the font names itself.
    assert_eq!(
        own.named("vERDANA"),
        Some(format!("{prefix}Verdana").as_str())
    );
    assert_eq!(
        own.named("Georgia"),
        file.as_deref().unwrap().named("georgia")
    );
    assert_eq!(own.named("Arial"), None);
    assert_eq!(file.as_deref().unwrap().named("Verdana"), None);
    // Each of its faces, named so.
    let faces = own.take();
    assert_eq!(faces.len(), 2);
    let families: Vec<_> = faces
        .iter()
        .map(|face| Face::all(face)[0].family().unwrap())
        .collect();
    assert_eq!(
        families,
        [format!("{prefix}Verdana"), format!("{files}Georgia")]
    );
}

#[test]
fn the_same_faces_of_a_family_are_named_the_same_however_theyre_brought() {
    let (Some(verdana), Some(bold), Some(georgia)) = (
        macs_font("Verdana.ttf"),
        macs_font("Verdana Bold.ttf"),
        macs_font("Georgia.ttf"),
    ) else {
        return;
    };
    let alone = Fonts::new(vec![verdana.clone()], None).unwrap();
    let again = Fonts::new(vec![verdana.clone()], None).unwrap();
    let with = Fonts::new(vec![georgia, verdana.clone()], None).unwrap();
    assert_eq!(prefix_of(&alone, "Verdana"), prefix_of(&again, "Verdana"));
    assert_eq!(prefix_of(&alone, "Verdana"), prefix_of(&with, "Verdana"));
    let face = alone.take();
    assert_eq!(face, again.take());
    assert_eq!(face[..], with.take()[1..]);
    // With another face of its family, both are another family's.
    let both = Fonts::new(vec![verdana.clone(), bold.clone()], None).unwrap();
    assert_ne!(prefix_of(&both, "Verdana"), prefix_of(&alone, "Verdana"));
    assert_eq!(
        prefix_of(&both, "Verdana"),
        prefix_of(&both, "Verdana Bold")
    );
    assert_eq!(
        prefix_of(&both, "Verdana"),
        prefix_of(&both, "Verdana-Bold")
    );
    // Whichever comes first.
    let turned = Fonts::new(vec![bold, verdana], None).unwrap();
    assert_eq!(prefix_of(&turned, "Verdana"), prefix_of(&both, "Verdana"));
}

#[test]
fn fonts_followed_by_another_files_are_found_with_their_own_files_then_those() {
    let (Some(verdana), Some(georgia), Some(times)) = (
        macs_font("Verdana.ttf"),
        macs_font("Georgia.ttf"),
        macs_font("Times New Roman.ttf"),
    ) else {
        return;
    };
    let file = Fonts::new(vec![georgia], None);
    let own = Fonts::new(vec![verdana], file).unwrap();
    let other = Fonts::new(vec![times], None);
    let followed = own.chain(other.clone());
    assert_eq!(followed.named("Verdana"), own.named("Verdana"));
    assert_eq!(followed.named("Georgia"), own.named("Georgia"));
    assert_eq!(
        followed.named("Times New Roman"),
        other.as_deref().unwrap().named("Times New Roman")
    );
    // Its own and its file's taken with it, the other file's with that.
    assert!(own.take().is_empty());
    assert_eq!(followed.take().len(), 3);
    assert!(other.unwrap().take().is_empty());
    let file = Fonts::new(vec![b"file".to_vec()], None);
    let own = Fonts::new(vec![b"own".to_vec()], file).unwrap();
    let followed = own.chain(Fonts::new(vec![b"other".to_vec()], None));
    let taken = followed.take();
    assert_eq!(
        taken,
        [b"own".to_vec(), b"file".to_vec(), b"other".to_vec()]
    );
}

/// A collection of a face of each of `families`, each its name table and
/// a table of `length` bytes they all share.
fn sharing(families: &[&str], length: usize) -> Vec<u8> {
    let names: Vec<Vec<u8>> = families
        .iter()
        .map(|family| {
            let text: Vec<u8> = family.encode_utf16().flat_map(u16::to_be_bytes).collect();
            let length = u16::try_from(text.len()).unwrap();
            // Format 0, one name, its text after it: Windows' family name.
            [0, 1, 18, 3, 1, 0x409, 1, length, 0]
                .into_iter()
                .flat_map(u16::to_be_bytes)
                .chain(text)
                .collect()
        })
        .collect();
    let directory = 12 + 2 * 16;
    let mut at = 12 + families.len() * (4 + directory);
    let shared = at + names.iter().map(Vec::len).sum::<usize>();
    let mut bytes = b"ttcf\0\x01\0\0".to_vec();
    bytes.extend(u32::try_from(families.len()).unwrap().to_be_bytes());
    let u32_of = |value: usize| u32::try_from(value).unwrap().to_be_bytes();
    for face in 0..families.len() {
        bytes.extend(u32_of(12 + 4 * families.len() + face * directory));
    }
    for name in &names {
        bytes.extend([0, 1, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0]);
        for (tag, from, length) in [(b"glyf", shared, length), (b"name", at, name.len())] {
            bytes.extend(tag);
            bytes.extend([0; 4]);
            bytes.extend(u32_of(from));
            bytes.extend(u32_of(length));
        }
        at += name.len();
    }
    bytes.extend(names.concat());
    bytes.resize(shared + length, 0);
    bytes
}

#[test]
fn a_tracks_fonts_are_kept_to_256_mb_renamed_and_faces_past_that_left_out() {
    // A file of a quarter of that, renamed four times over, as a
    // collection's faces share their tables.
    let families = ["A", "B", "C", "D"];
    let fonts = Fonts::new(vec![sharing(&families, MAX_FONTS / 4)], None).unwrap();
    for family in &families[..3] {
        assert!(fonts.named(family).is_some(), "{family}");
    }
    assert_eq!(fonts.named("D"), None);
    let kept = fonts.take();
    assert_eq!(kept.len(), 3);
    assert!(kept.iter().map(Vec::len).sum::<usize>() <= MAX_FONTS);
    // Smaller, all of them.
    let fonts = Fonts::new(vec![sharing(&families, 1000)], None).unwrap();
    assert!(families.iter().all(|family| fonts.named(family).is_some()));
    assert_eq!(fonts.take().len(), 4);
}

#[test]
fn a_lines_fonts_are_numbered_from_1_as_they_come_up_to_255() {
    let mut text = TextBuilder::with_capacity(1);
    let (a, b) = (Arc::from("A"), Arc::from("B"));
    assert_eq!([text.font(&a), text.font(&b), text.font(&a)], [1, 2, 1]);
    for number in 3..=u8::MAX {
        assert_eq!(text.font(&Arc::from(number.to_string())), number);
    }
    assert_eq!(text.font(&Arc::from("past")), 0, "the settings'");
    assert_eq!(text.font(&b), 2);
    let font = text.font(&b);
    text.push(
        'x',
        Span {
            font,
            ..Span::default()
        },
    );
    let text = text
        .finish((Placement::Bottom, Align::Center), None)
        .unwrap();
    assert_eq!((text.fonts.len(), text.spans[0].font), (255, 2));
    assert_eq!(text.size, 1.0);
}

#[test]
fn a_formats_fonts_are_numbered_from_0_as_they_come_up_to_254() {
    let mut fonts = Vec::new();
    assert_eq!(font_number("A", &mut fonts), Some(0));
    assert_eq!(font_number("B", &mut fonts), Some(1));
    assert_eq!(font_number("A", &mut fonts), Some(0));
    for number in 2..u8::MAX {
        assert_eq!(font_number(&number.to_string(), &mut fonts), Some(number));
    }
    assert_eq!(font_number("past", &mut fonts), None);
    assert_eq!(font_number("B", &mut fonts), Some(1));
    assert_eq!(fonts.len(), 255);
}

/// A marquee moving up through a sample, `scrolls` in and out, held still
/// for `delay` of it, `at` so far through it.
fn marquee(scrolls: (bool, bool), delay: f32, at: f32) -> Marquee {
    Marquee {
        direction: ScrollDirection::Up,
        scrolls,
        delay,
        length: 2.0,
        from: 0.0,
        at,
    }
}

#[test]
fn a_marquee_comes_in_holds_and_goes_out_at_an_even_speed() {
    // 30 to come in, 10 to go out: its three quarters not held shared so.
    let moved = |scrolls, delay, at| marquee(scrolls, delay, at).offset((30.0, 10.0));
    let both = (true, true);
    let ways = [
        (0.0, -30.0),
        (0.281_25, -15.0),
        (0.562_5, 0.0),
        (0.8125, 0.0),
        (0.906_25, 5.0),
        (1.0, 10.0),
    ];
    for (at, way) in ways {
        assert_eq!(moved(both, 0.25, at), way, "{at}");
    }
    // In alone, held at its end; out alone, held at its start.
    assert_eq!(moved((true, false), 0.25, 0.375), -15.0);
    assert_eq!(moved((true, false), 0.25, 0.9), 0.0);
    assert_eq!(moved((false, true), 0.25, 0.1), 0.0);
    assert_eq!(moved((false, true), 0.25, 0.625), 5.0);
    // Held throughout, or with nowhere to go.
    assert_eq!(moved(both, 1.0, 0.5), 0.0);
    assert_eq!(moved((false, false), 0.0, 0.5), 0.0);
    assert_eq!(moved((false, true), 0.0, 0.0), 0.0, "still where it starts");
    assert_eq!(moved(both, 0.0, 1.5), 10.0, "past its end, just outside");
    assert_eq!(marquee(both, 0.0, 0.5).offset((-5.0, -5.0)), 0.0);
    // No way out: all its time is its way in.
    assert_eq!(marquee(both, 0.0, 0.25).offset((10.0, -5.0)), -7.5);
    // No way in: all of it its way out.
    assert_eq!(marquee(both, 0.0, 0.5).offset((-5.0, 10.0)), 5.0);
}

#[test]
fn text_that_scrolls_is_read_again_as_its_cue_plays() {
    let mut text = parse_plain("x").unwrap();
    let still = text.clone();
    // Its cue from half way through its sample, 8 seconds long.
    let scrolling = Marquee {
        length: 8.0,
        from: 0.5,
        ..marquee((true, true), 0.0, 0.5)
    };
    text.text_box = Some(Box::new(TextBox {
        rect: [0.0, 0.0, 1.0, 1.0],
        marquee: Some(scrolling),
    }));
    assert_eq!(text.marquee(), Some(&scrolling));
    assert_eq!(still.marquee(), None);
    let content = CueContent {
        texts: vec![still, text],
        bitmaps: Vec::new(),
    };
    let mut queue = CueQueue::default();
    queue.push(Cue::new(1.0, Some(5.0), Some(Arc::new(content))));
    let mut at = |time| queue.showing(time)[0].texts[1].marquee().unwrap().at;
    assert_eq!(at(1.0), 0.5);
    assert_eq!(at(3.0), 0.75);
    assert_eq!(at(4.0), 0.875);
    assert_eq!(scrolling.at(16_000).at, 1.0, "no further than its end");
}

#[test]
fn without_drawings_a_line_is_its_words_alone_as_they_look() {
    let script = Script::parse("");
    let read = |words: &str| {
        let source = format!("0,0,Default,,0,0,0,,{words}");
        let line = Dialogue::parse(&source);
        ass::parse(line.text, Some((&script, &line))).unwrap()
    };
    let text = read(r"{\p1}m 0 0 l 8 0 8 8{\p0\i1}a\h{\p1}m 0 0 l 4 0 4 4{\p0\i0}b{\p1}m 0 0");
    assert_eq!(text.text, "\u{a0}a\u{a0}\u{a0}b\u{a0}");
    let bare = text.without_drawings().unwrap();
    // The hard space stays.
    assert_eq!(bare.text, "a\u{a0}b");
    assert_eq!(bare.styled.as_ref().unwrap().drawings, []);
    let italic: Vec<(usize, bool)> = bare
        .spans
        .iter()
        .map(|span| (span.len, span.italic))
        .collect();
    assert_eq!(italic, [(3, true), (1, false)]);
    // Those either side of one alike, one again.
    let between = read(r"a{\p1\i1}m 0 0 l 8 0 8 8{\p0\i0}b")
        .without_drawings()
        .unwrap();
    assert_eq!((between.text.as_str(), between.spans.len()), ("ab", 1));
    // The spaces they kept at the starts and ends of rows left out too, as
    // the line's read without its script; none of nothing but drawings.
    let square = r"{\p1}m 0 0 l 8 0 8 8{\p0}";
    let spaced = read(&format!(r"{square} a {square}\N {square}"));
    assert_eq!(spaced.text, "\u{a0} a \u{a0}\n\u{a0}");
    let bare = spaced.without_drawings().unwrap();
    assert_eq!(bare.text, "a\n");
    assert_eq!(bare.spans.iter().map(|span| span.len).sum::<usize>(), 2);
    assert_eq!(read(&format!("{square} {square}")).without_drawings(), None);
    // Without any, or without a script, it's as it was.
    let plain = read(r"{\i1}a{\i0}b");
    assert_eq!(plain.clone().without_drawings(), Some(plain));
    let bare = ass::parse_ass(r"a{\p1}m 0 0 l 8 0 8 8").unwrap();
    assert_eq!(bare.clone().without_drawings(), Some(bare));
}

/// `count` cues a quarter second long, each `apart` after the one before,
/// from `from`, saying where they are in it; open, if `open`, till the
/// next.
fn burst(count: usize, from: f64, apart: f64, open: bool) -> Vec<Cue> {
    (0..count)
        .map(|at| {
            let start = from + at as f64 * apart;
            let content = CueContent {
                texts: parse_plain(&at.to_string()).into_iter().collect(),
                bitmaps: Vec::new(),
            };
            let end = (!open).then_some(start + 0.25);
            Cue::new(start, end, Some(Arc::new(content)))
        })
        .collect()
}

/// How many cues `work` has a queue look at.
fn looked_at(work: impl FnOnce()) -> usize {
    LOOKED.with(|looked| looked.set(0));
    work();
    LOOKED.with(std::cell::Cell::get)
}

fn said(showing: &Showing) -> Vec<&str> {
    showing
        .iter()
        .map(|cue| cue.texts[0].text.as_str())
        .collect()
}

/// A burst of cues decoded at once, many to a frame, is queued looking at
/// each a few times at the most, those open or not, and with one open
/// ahead of them, as after a seek back; and shows as it would one at a
/// time.
#[test]
fn a_burst_of_cues_is_queued_looking_at_each_a_few_times() {
    for (open, ahead) in [(false, false), (true, false), (true, true)] {
        let mut queue = CueQueue::default();
        if ahead {
            queue.queue(0.0, [cue(50.0, None)]);
        }
        // Decoded a step before: kept, and looked at once.
        queue.queue(0.0, burst(10, 0.0, 0.01, open));
        let cues = burst(10_000, 1.0, 0.003, open);
        let looked = looked_at(|| queue.queue(0.0, cues));
        assert!(
            looked <= 3 * 10_011,
            "{looked}, open: {open}, ahead: {ahead}"
        );
        assert_eq!(queue.cues.len(), 10_010 + usize::from(ahead));
        // 1.0 + 2000 × 0.003.
        let showing = queue.showing(7.0001);
        // Those a quarter second long since 6.75, or the one open since 7.
        let first = if open { 2000 } else { 1917 };
        let expected: Vec<String> = (first..=2000).map(|at: usize| at.to_string()).collect();
        assert_eq!(said(&showing), expected, "open: {open}, ahead: {ahead}");
    }
    // A burst queued a cue at a time looks at the cues behind it for each.
    let mut queue = CueQueue::default();
    let looked = looked_at(|| {
        for cue in burst(2_000, 1.0, 0.003, false) {
            queue.queue(0.0, [cue]);
        }
    });
    assert!(looked > 1_000_000, "{looked}");
}

/// Past the most kept, the cues over longest are forgotten first, then
/// those starting furthest ahead, the playhead's own kept; and the cue
/// open at the playhead still ends at the next.
#[test]
fn cues_past_the_most_kept_are_forgotten_those_over_longest_first() {
    let mut queue = CueQueue::default();
    // Half over by 30 s, half ahead of it.
    let half = KEPT / 2 + 5;
    queue.queue(30.0, burst(half, 29.9 - half as f64 * 0.001, 0.001, false));
    queue.queue(30.0, burst(half, 30.0, 0.001, false));
    assert_eq!(queue.cues.len(), KEPT);
    let starts = |queue: &CueQueue| (queue.cues[0].start, queue.cues[KEPT - 1].start);
    let (first, last) = starts(&queue);
    assert!(
        (first - (29.9 - half as f64 * 0.001 + 0.01)).abs() < 1e-6,
        "{first}"
    );
    assert!(
        (last - (30.0 + (half - 1) as f64 * 0.001)).abs() < 1e-6,
        "{last}"
    );
    // All ahead of it: those furthest ahead go.
    let mut queue = CueQueue::default();
    queue.queue(0.0, [cue(0.0, None)]);
    queue.queue(0.0, burst(KEPT + 10, 1.0, 0.001, false));
    assert_eq!(queue.cues.len(), KEPT);
    let (first, last) = starts(&queue);
    assert_eq!(first, 0.0);
    assert!(
        (last - (1.0 + (KEPT - 2) as f64 * 0.001)).abs() < 1e-6,
        "{last}"
    );
    assert_eq!(said(&queue.showing(0.5)), ["x"], "open till the next");
    assert_eq!(said(&queue.showing(1.0)), ["0"]);
}

/// A cue decoded again without an end waits for one again, and with one
/// no longer does; one open after a seek back ends only at a cue after
/// it.
#[test]
fn open_cues_decoded_again_or_ahead_end_as_they_did() {
    let mut queue = CueQueue::default();
    queue.push(cue(1.0, Some(2.0)));
    queue.push(cue(1.0, None));
    assert_eq!(queue.showing(3.0).len(), 1, "open again");
    queue.push(cue(4.0, Some(5.0)));
    assert_eq!(queue.showing(4.5).len(), 1, "ended at the next");
    queue.push(cue(6.0, None));
    queue.push(cue(6.0, Some(7.0)));
    queue.push(cue(8.0, Some(9.0)));
    assert_eq!(queue.cues.iter().filter(|cue| cue.end.is_none()).count(), 0);
    assert_eq!(queue.open, 0);
    // Open far ahead, then cues before it decoded after a seek back.
    let mut queue = CueQueue::default();
    queue.push(cue(50.0, None));
    for start in [10.0, 20.0, 30.0] {
        queue.push(cue(start, Some(start + 1.0)));
    }
    assert_eq!(queue.cues[3].end, None, "{:?}", queue.cues[3].end);
    queue.push(cue(51.0, Some(52.0)));
    assert_eq!(queue.cues[3].end, Some(51.0));
    assert_eq!(queue.open, 0);
}
