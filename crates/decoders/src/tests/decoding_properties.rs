use std::cell::OnceCell;
use std::collections::VecDeque;
use std::sync::LazyLock;

use ffmpeg::{Rational, codec};
use hegel::TestCase;
use hegel::generators as gs;

use super::tests::settled;
use super::*;
use crate::keyframe::Keyframes;
use crate::pool::{Policy, Pool};
use crate::testing::{fixture, open_gop_clip, packets, pool, setup};

/// A clip of H.264, with frames that show after others that follow them,
/// and some that none refers to: its parameters, time base and packets,
/// and its runs, from each keyframe to the next, by packet.
struct Clip {
    parameters: codec::Parameters,
    time_base: Rational,
    packets: Vec<Packet>,
    runs: Vec<(usize, usize)>,
}

thread_local! {
    static CLIPS: OnceCell<Vec<Clip>> = const { OnceCell::new() };
}

/// The clips. The fixture's two seconds, a keyframe at the start of each,
/// an IDR. Four seconds, a keyframe a second, the first an IDR, the rest
/// I-frames of open GOPs, which pictures before them refer past.
fn with_clip<T>(which: usize, f: impl FnOnce(&Clip) -> T) -> T {
    CLIPS.with(|clips| {
        let clips = clips.get_or_init(|| {
            [fixture("clip.mp4"), open_gop_clip()]
                .iter()
                .map(|path| {
                    let (parameters, time_base, packets) = packets(path);
                    let keyframes: Vec<_> = (0..packets.len())
                        .filter(|&at| packets[at].is_key())
                        .chain([packets.len()])
                        .collect();
                    let runs = keyframes.windows(2).map(|run| (run[0], run[1])).collect();
                    Clip {
                        parameters,
                        time_base,
                        packets,
                        runs,
                    }
                })
                .collect()
        });
        f(&clips[which])
    })
}

/// Counts the frames each job put out.
#[derive(Default)]
struct Counting {
    /// The frames of the job under way, and of the one before it.
    frames: Mutex<(usize, usize)>,
}

impl Watch for Counting {
    fn ring(&self) {
        let mut frames = self.frames.lock();
        *frames = (0, frames.0);
    }

    fn frame(&self) {
        self.frames.lock().0 += 1;
    }
}

/// A run given: of which clip, where its packets start and end, those
/// given, by index, each with whether it's left out, and whether its end's
/// given.
struct Run {
    clip: usize,
    start: usize,
    end: usize,
    given: Vec<(usize, bool)>,
    ended: bool,
}

impl Run {
    /// Its frames that come out, by number, in order: all given but those
    /// left out that none refers to, and those shown before its keyframe,
    /// which refer to pictures before it.
    fn expected(&self) -> Vec<i64> {
        with_clip(self.clip, |clip| {
            let keyframes = Keyframes::of(&clip.parameters).unwrap();
            let first = clip.packets[self.start].pts().unwrap();
            let mut frames: Vec<_> = (self.given.iter())
                .filter(|&&(at, left_out)| {
                    !left_out || keyframes.referred_to(clip.packets[at].data().unwrap())
                })
                .filter(|&&(at, _)| clip.packets[at].pts().unwrap() >= first)
                .map(|&(at, _)| number(clip.time_base, clip.packets[at].pts().unwrap()))
                .collect();
            frames.sort_unstable();
            frames
        })
    }
}

impl Run {
    /// Whether it was given frames shown before its keyframe.
    fn leading(&self) -> bool {
        with_clip(self.clip, |clip| {
            let first = clip.packets[self.start].pts().unwrap();
            (self.given.iter()).any(|&(at, _)| clip.packets[at].pts().unwrap() < first)
        })
    }
}

/// The number of the frame at `time`, at 25 fps.
fn number(time_base: Rational, time: i64) -> i64 {
    (time as f64 * f64::from(time_base) * 25.0).round() as i64
}

/// A thread decoding runs of the clip as they're given, some packets left
/// out, each ended or let go of, its frames taken as they come.
struct Feeding {
    /// Which clip.
    clip: usize,
    decoding: Decoding,
    counting: Arc<Counting>,
    /// Given since it was last let go of: the first one's frames come out
    /// now, and the last one's packets are given now.
    runs: VecDeque<Run>,
    /// The frames taken of the first run, by number.
    taken: Vec<i64>,
    /// Its frames are copied back to memory.
    in_memory: bool,
}

impl Feeding {
    /// The run given now, a new one where there's none or the last is
    /// ended.
    fn giving(&mut self, tc: &TestCase) -> &mut Run {
        if self.runs.back().is_none_or(|run| run.ended) {
            let runs = with_clip(self.clip, |clip| clip.runs.clone());
            let (start, end) = tc.draw(gs::sampled_from(runs));
            self.runs.push_back(Run {
                clip: self.clip,
                start,
                end,
                given: Vec::new(),
                ended: false,
            });
        }
        self.runs.back_mut().unwrap()
    }

    /// Take in what came out: a frame of the first run, after those taken,
    /// or its end, once all of its frames are out.
    fn came(&mut self, out: Out, tc: &TestCase) {
        let run = self
            .runs
            .front()
            .expect("a run given since it was let go of");
        match out {
            Out::Frame(frame) => {
                if self.in_memory {
                    assert!(!crate::is_hardware_frame(&frame), "in memory");
                }
                let time_base = with_clip(self.clip, |clip| clip.time_base);
                let number = number(time_base, frame.timestamp().unwrap());
                assert!(
                    run.expected().contains(&number),
                    "frame {number}, not given"
                );
                assert!(
                    self.taken.last().is_none_or(|&last| last < number),
                    "frame {number} after {:?}",
                    self.taken
                );
                self.taken.push(number);
            }
            Out::Ended => {
                assert!(run.ended, "an end not given");
                assert_eq!(self.taken, run.expected(), "all of the run's frames");
                if self.taken.len() < run.given.len() {
                    tc.event("frames left out not decoded");
                }
                if run.leading() {
                    tc.event("frames shown before its keyframe given");
                }
                self.runs.pop_front();
                self.taken.clear();
            }
        }
    }
}

#[hegel::state_machine]
impl Feeding {
    /// The next packets of the run given now, as many as it has left at
    /// most, each left out or not.
    #[rule]
    fn give(&mut self, tc: TestCase) {
        let count = tc.draw(gs::integers::<usize>().min_value(1).max_value(25));
        for _ in 0..count {
            let left_out = tc.draw(gs::booleans());
            let run = self.giving(&tc);
            let next = run.start + run.given.len();
            if next == run.end {
                return;
            }
            run.given.push((next, left_out));
            let packet = with_clip(self.clip, |clip| clip.packets[next].clone());
            assert!(self.decoding.give(Job::Packet { packet, left_out }));
        }
    }

    /// The end of the run given now: one of none where there's none.
    #[rule]
    fn end(&mut self, tc: TestCase) {
        self.giving(&tc).ended = true;
        assert!(self.decoding.give(Job::End));
    }

    /// What came out first, if anything has.
    #[rule]
    fn take(&mut self, tc: TestCase) {
        if let Some(out) = self.decoding.take() {
            self.came(out, &tc);
        }
    }

    /// Of each run ended, everything, as it comes.
    #[rule]
    fn finish(&mut self, tc: TestCase) {
        while self.runs.front().is_some_and(|run| run.ended) {
            let out = self.decoding.next_out().expect("its end to come");
            self.came(out, &tc);
        }
        if self.runs.is_empty() {
            tc.event("all finished");
        }
    }

    /// Let go of all it was given: after a seek.
    #[rule]
    fn let_go(&mut self, _: TestCase) {
        self.decoding.let_go();
        self.runs.clear();
        self.taken.clear();
    }

    /// Settled, it holds no more frames than it decodes ahead of those
    /// taken, but for those of the job that took it there, as an end's.
    #[rule]
    fn settle(&mut self, tc: TestCase) {
        let (_, out) = settled(&self.decoding);
        let (now, before) = *self.counting.frames.lock();
        let most = (self.decoding.most_ahead() - 1).saturating_add(now + before);
        assert!(out <= most, "{out} out, {most} at most");
        if out > self.decoding.most_ahead() {
            tc.event("more out than it decodes ahead, of one job");
        }
    }
}

/// Runs of H.264 given, each from a keyframe, an IDR or an I-frame of an
/// open GOP, ended or let go of, some packets left out, their frames taken
/// as they come, or after a while, decoded on the GPU or not, copied back
/// to memory or not: each run's frames come out in order, all but those
/// left out that none refers to and those shown before its keyframe, then
/// its end. None of what's let go of comes out. (A thread that stops once
/// its decoder goes on in software, `gpu_only`, takes nothing more after
/// it: not this.)
#[hegel::test(test_cases = 200)]
fn each_run_given_comes_out_in_order_but_for_frames_left_out_or_shown_before_its_keyframe(
    tc: TestCase,
) {
    static POOL: LazyLock<&'static Pool> = LazyLock::new(|| pool(Policy::NONE));
    // As often a few, which the frames of a run fill, as any number.
    let most_ahead = tc.draw(hegel::one_of!(
        gs::integers::<usize>().max_value(8),
        gs::integers::<usize>()
    ));
    let (hardware, in_memory, playing) = tc.draw(hegel::tuples!(
        gs::booleans(),
        gs::booleans(),
        gs::booleans()
    ));
    let clip = tc.draw(gs::integers::<usize>().max_value(1));
    let counting = Arc::new(Counting::default());
    let (parameters, time_base) = with_clip(clip, |clip| (clip.parameters.clone(), clip.time_base));
    let open = move || {
        let setup = setup(&parameters, time_base);
        Decoder::open(*POOL, &parameters, hardware, setup).ok()
    };
    let options = Options {
        most_ahead,
        in_memory,
        gpu_only: false,
        playing,
    };
    let decoding = Decoding::spawn("test", open, options, counting.clone()).unwrap();
    assert!(decoding.opened());
    let feeding = Feeding {
        clip,
        decoding,
        counting,
        runs: VecDeque::new(),
        taken: Vec::new(),
        in_memory,
    };
    hegel::stateful::machine(feeding).run(tc);
}

/// However many frames out it's told keep it from decoding, it's kept by
/// as many, one at least.
#[hegel::test]
fn however_many_frames_ahead_its_told_it_decodes_one_at_least(tc: TestCase) {
    let most_ahead = tc.draw(gs::integers::<usize>());
    let options = Options {
        most_ahead,
        in_memory: tc.draw(gs::booleans()),
        gpu_only: tc.draw(gs::booleans()),
        playing: tc.draw(gs::booleans()),
    };
    let decoding =
        Decoding::spawn("test", || None, options, Arc::new(Counting::default())).unwrap();
    assert_eq!(decoding.most_ahead(), most_ahead.max(1));
}
