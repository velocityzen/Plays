use hegel::TestCase;
use hegel::generators::{self as gs, Generator};

use super::*;
use crate::ass::{Dialogue, Script};
use crate::text::parse_plain;

/// `text`'s spans cover it, none of them empty, each of whole letters.
pub(crate) fn assert_covered(text: &Text) {
    let mut at = 0;
    for span in &text.spans {
        assert!(span.len > 0);
        at += span.len;
        assert!(text.text.is_char_boundary(at));
    }
    assert_eq!(at, text.text.len());
}

/// `text` is lines, none blank or begun or ended blank, its spans covering
/// it, each a different style from the one before.
pub(crate) fn assert_well_formed(text: &Text) {
    assert_covered(text);
    for pair in text.spans.windows(2) {
        assert_ne!(Span { len: 0, ..pair[0] }, Span { len: 0, ..pair[1] });
    }
    assert!(text.text.chars().any(|c| !matches!(c, ' ' | '\n')));
    for line in text.text.split('\n') {
        assert_eq!(line.trim_matches(' '), line);
    }
}

/// A text of `chars`, each in its style, as a writer may be given one and
/// a builder wouldn't make it: spaced at the ends of its lines, some lines
/// blank, broken by `\r` too.
pub(crate) fn text_of(chars: &[(char, Span)]) -> Text {
    let mut text = TextBuilder::with_capacity(1);
    text.push('x', Span::default());
    let mut text = text
        .finish((Placement::Bottom, Align::Center), None)
        .unwrap();
    text.text = chars.iter().map(|(c, _)| *c).collect();
    text.spans.clear();
    for (c, style) in chars {
        match text.spans.last_mut() {
            Some(span) if Span { len: 0, ..*span } == Span { len: 0, ..*style } => {
                span.len += c.len_utf8();
            }
            _ => text.spans.push(Span {
                len: c.len_utf8(),
                ..*style
            }),
        }
    }
    text
}

/// Karaoke syllables of any kinds and lengths, in hundredths of a second,
/// less than none too, each with a word.
#[hegel::composite]
fn karaoke(tc: &TestCase) -> Vec<(&'static str, i32, String)> {
    let syllable = || {
        hegel::compose!(|tc| {
            let name = tc.draw(gs::sampled_from(vec!["k", "K", "kf", "ko"]));
            let length = tc.draw(gs::integers::<i32>().min_value(-999).max_value(999));
            (
                name,
                length,
                tc.draw(gs::from_regex(r"[a-z]{1,3}").fullmatch(true)),
            )
        })
    };
    tc.draw(gs::vecs(syllable()).min_size(1).max_size(7))
}

/// When each letter of `syllables` is sung, in milliseconds, for how long
/// and how, as libass times them: each from when the one before ends, so
/// earlier after one less than none long; a syllable of no length sung as
/// the one before is part of it.
fn timed(syllables: &[(&str, i32, String)]) -> Vec<(f64, f64, KaraokeEffect)> {
    let mut letters = Vec::new();
    let mut run: Option<(f64, f64, KaraokeEffect)> = None;
    for (name, length, word) in syllables {
        let effect = match *name {
            "k" => KaraokeEffect::Switch,
            "ko" => KaraokeEffect::Outline,
            _ => KaraokeEffect::Sweep,
        };
        let length = f64::from(*length) * 10.0;
        run = match run {
            Some(same) if length == 0.0 && same.2 == effect => Some(same),
            Some((start, before, _)) => Some((start + before, length, effect)),
            None => Some((0.0, length, effect)),
        };
        letters.extend(word.chars().map(|_| run.unwrap()));
    }
    letters
}

/// A cue of `syllables`, as decoded, and a queue showing it from 0.
fn sung(syllables: &[(&str, i32, String)]) -> (Text, CueQueue) {
    let words: String = syllables
        .iter()
        .map(|(name, length, word)| format!(r"{{\{name}{length}}}{word}"))
        .collect();
    let script = Script::parse("");
    let source = format!("0,0,Default,,0,0,0,,{words}");
    let line = Dialogue::parse(&source);
    let text = ass::parse(line.text, Some((&script, &line))).unwrap();
    let content = Arc::new(CueContent {
        texts: vec![text.clone()],
        bitmaps: Vec::new(),
    });
    let mut queue = CueQueue::default();
    queue.push(Cue::new(0.0, None, Some(content)));
    (text, queue)
}

/// Each letter's look in `text`.
fn looks(text: &Text) -> Vec<Look> {
    text.spans
        .iter()
        .flat_map(|span| std::iter::repeat_n(span.look.unwrap(), span.len))
        .collect()
}

/// Karaoke shown at two times, the second no earlier: each letter before
/// its syllable starts is in its secondary color, outlined unless it's
/// `\ko`'s; while it's sung, in its color and part way through, a sweep
/// no less far on later and the others all through; once it's over,
/// or from its start if it's less than none long, as it was decoded.
#[hegel::test]
fn karaoke_shows_sung_what_is_due_by_then(tc: TestCase) {
    let syllables = tc.draw(karaoke());
    let (text, mut queue) = sung(&syllables);
    let first = tc.draw(gs::floats::<f64>().min_value(0.0).max_value(10.0));
    let then = tc.draw(gs::floats::<f64>().min_value(first).max_value(10.0));
    let mut sweeps = Vec::new();
    for time in [first, then] {
        let showing = queue.showing(time);
        let shown = &showing[0].texts[0];
        assert_eq!(shown.text, text.text);
        let ms = time * 1000.0;
        let mut parts = Vec::new();
        for ((look, decoded), (start, length, effect)) in looks(shown)
            .into_iter()
            .zip(looks(&text))
            .zip(timed(&syllables))
        {
            assert_eq!(look.syllable(), None);
            let outlined = effect != KaraokeEffect::Outline;
            if ms < start {
                assert_eq!(look.fill, decoded.secondary);
                let outline = decoded.outline & if outlined { !0 } else { 0xffff_ff00 };
                assert_eq!(look.outline, outline);
                assert_eq!(look.singing(), None);
                parts.push(0.0);
            } else if ms < start + length {
                assert_eq!((look.fill, look.outline), (decoded.fill, decoded.outline));
                let singing = look.singing().unwrap();
                assert_eq!(singing.outlined, outlined);
                if effect == KaraokeEffect::Sweep {
                    assert!((0.0..=1.0).contains(&singing.part), "{singing:?}");
                } else {
                    assert_eq!(singing.part, 1.0);
                }
                parts.push(singing.part);
            } else {
                assert_eq!((look.fill, look.outline), (decoded.fill, decoded.outline));
                assert_eq!(look.singing(), None);
                parts.push(1.0);
            }
        }
        sweeps.push(parts);
    }
    for (first, then) in sweeps[0].iter().zip(&sweeps[1]) {
        assert!(first <= then, "{sweeps:?}");
    }
}

/// A cue shown again at the same time, unchanged, is the one shown.
#[hegel::test]
fn a_cue_shown_again_at_the_same_time_is_the_same(tc: TestCase) {
    let (_, mut queue) = sung(&tc.draw(karaoke()));
    let time = tc.draw(gs::floats::<f64>().min_value(0.0).max_value(10.0));
    let showing = queue.showing(time);
    assert!(Arc::ptr_eq(&showing[0], &queue.showing(time)[0]));
}

/// What can happen to a queue: a cue decoded (starting, perhaps ending,
/// and saying a letter or clearing the screen), a seek, the delay set,
/// and the cues showing asked for; times in quarter seconds, so cues
/// start together or well apart, a cue's start maybe a little after,
/// within or past when a queue takes two as starting together.
#[derive(Clone, Copy, Debug)]
enum Step {
    Push(f64, Option<f64>, Option<char>),
    Seek(f64, f64),
    Delay(f64),
    Speed(f64),
    Show(f64),
}

#[hegel::composite]
fn step(tc: &TestCase) -> Step {
    let quarters = |most: u16| {
        gs::integers::<u16>()
            .max_value(most)
            .map(|q| f64::from(q) / 4.0)
    };
    // Mostly cues decoded and shown, so there's often something to show.
    match tc.draw(gs::integers::<u8>().max_value(7)) {
        0..=3 => {
            // Often within a couple of seconds of each other, so cues start
            // together or one just after another.
            let start = if tc.draw(gs::booleans()) {
                tc.draw(quarters(8))
            } else {
                tc.draw(quarters(400))
            } + tc.draw(gs::sampled_from(vec![0.0, 0.0004, 0.002]));
            let lasting = tc.draw(gs::optional(quarters(40)));
            let letter = tc.draw(gs::optional(gs::sampled_from(vec!['a', 'b'])));
            Step::Push(start, lasting.map(|lasting| start + lasting), letter)
        }
        4 => {
            // Often in place, or near the cues that start together.
            let from = tc.draw(quarters(480));
            match tc.draw(gs::integers::<u8>().max_value(2)) {
                0 => Step::Seek(from, from),
                1 => Step::Seek(from, tc.draw(quarters(8))),
                _ => Step::Seek(from, tc.draw(quarters(480))),
            }
        }
        5 => match tc.draw(gs::booleans()) {
            true => Step::Delay(tc.draw(quarters(40)) - 5.0),
            // 25 frames a second to 23.976, and back; one as it's timed;
            // and none or less, or no number, which is taken as one.
            false => Step::Speed(tc.draw(gs::sampled_from(vec![
                25.0 / (24000.0 / 1001.0),
                24000.0 / 1001.0 / 25.0,
                1.0,
                0.0,
                -2.0,
                f64::NAN,
                f64::INFINITY,
            ]))),
        },
        _ => {
            // Often where the cues that start together show.
            let most = if tc.draw(gs::booleans()) { 16 } else { 480 };
            Step::Show(tc.draw(quarters(most)))
        }
    }
}

/// A queue as a list: each cue's start, end and letter, in start order.
struct Model {
    delay: f64,
    speed: f64,
    cues: Vec<(f64, Option<f64>, char)>,
}

impl Model {
    /// The cues' time with the playhead at `time`.
    fn time(&self, time: f64) -> f64 {
        (time - self.delay) / self.speed
    }

    fn push(&mut self, start: f64, end: Option<f64>, letter: Option<char>) {
        for cue in &mut self.cues {
            if cue.1.is_none() && cue.0 < start {
                cue.1 = Some(start);
            }
        }
        let Some(letter) = letter else {
            return;
        };
        match self
            .cues
            .iter_mut()
            // One decoded twice if it starts within a millisecond.
            .find(|cue| (cue.0 - start).abs() < 0.001 && cue.2 == letter)
        {
            Some(known) => known.1 = end,
            None => {
                let at = self.cues.iter().filter(|cue| cue.0 <= start).count();
                self.cues.insert(at, (start, end, letter));
            }
        }
    }

    fn seek(&mut self, from: f64, to: f64) {
        let (from, to) = (self.time(from), self.time(to));
        for cue in &mut self.cues {
            let known = cue.0.max(from);
            if cue.1.is_none() && to > known {
                cue.1 = Some(known);
            }
        }
    }

    fn show(&mut self, time: f64) -> String {
        let time = self.time(time);
        self.cues.retain(|&(start, end, _)| {
            end.is_none_or(|end| end > time - KEEP) && start < time + KEEP
        });
        self.cues
            .iter()
            .filter(|&&(start, end, _)| start <= time && end.is_none_or(|end| end > time))
            .map(|cue| cue.2)
            .collect()
    }
}

#[hegel::test]
fn the_cues_showing_are_those_whose_time_it_is(tc: TestCase) {
    let mut queue = CueQueue::default();
    let mut model = Model {
        delay: 0.0,
        speed: 1.0,
        cues: Vec::new(),
    };
    for step in tc.draw(gs::vecs(step()).min_size(4).max_size(32)) {
        match step {
            Step::Push(start, end, letter) => {
                let content = letter.map(|letter| {
                    Arc::new(CueContent {
                        texts: parse_plain(&letter.to_string()).into_iter().collect(),
                        bitmaps: Vec::new(),
                    })
                });
                queue.push(Cue::new(start, end, content));
                model.push(start, end, letter);
            }
            Step::Seek(from, to) => {
                queue.seeked(from, to);
                model.seek(from, to);
            }
            Step::Delay(delay) => {
                queue.timing.delay = delay;
                model.delay = delay;
            }
            Step::Speed(speed) => {
                queue.timing.set_speed(speed);
                model.speed = if speed > 0.0 && speed.is_finite() {
                    speed
                } else {
                    1.0
                };
                assert_eq!(queue.timing.speed, model.speed);
            }
            Step::Show(time) => {
                let shown: String = queue
                    .showing(time)
                    .iter()
                    .map(|cue| cue.texts[0].text.as_str())
                    .collect();
                assert_eq!(shown, model.show(time), "at {time}");
            }
        }
    }
}

#[hegel::test]
fn a_track_shows_each_read_order_once(tc: TestCase) {
    let script = Script::parse("");
    let mut queue = CueQueue::default();
    // Each ReadOrder and the start of its first line, which is the one
    // that shows.
    let mut first: Vec<(i32, f64)> = Vec::new();
    for _ in 0..tc.draw(gs::integers::<usize>().min_value(1).max_value(12)) {
        let order = tc.draw(gs::integers::<i32>().min_value(0).max_value(4));
        let start = f64::from(tc.draw(gs::integers::<u8>().max_value(16))) / 4.0;
        let source = format!("{order},0,Default,,0,0,0,,{order}");
        let line = Dialogue::parse(&source);
        let content = CueContent {
            texts: ass::parse(line.text, Some((&script, &line)))
                .into_iter()
                .collect(),
            bitmaps: Vec::new(),
        };
        queue.push(Cue::new(start, Some(start + 1.0), Some(Arc::new(content))));
        if !first.iter().any(|(known, _)| *known == order) {
            first.push((order, start));
        }
    }
    first.sort_by(|a, b| a.1.total_cmp(&b.1));
    for quarter in 0..24 {
        let time = f64::from(quarter) / 4.0;
        let showing: Vec<Option<i32>> = queue
            .showing(time)
            .iter()
            .map(|cue| cue.texts[0].styled.as_ref()?.read_order)
            .collect();
        let due: Vec<Option<i32>> = first
            .iter()
            .filter(|(_, start)| *start <= time && time < start + 1.0)
            .map(|(order, _)| Some(*order))
            .collect();
        assert_eq!(showing, due, "at {time}");
    }
}
