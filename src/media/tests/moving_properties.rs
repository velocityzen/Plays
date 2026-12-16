use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// How a player moved before `Moving`: loose fields, changed as each of
/// its methods changed them.
#[derive(Debug, Default)]
struct Fields {
    scrubbing: bool,
    step: Option<f64>,
    stepping_to: Option<f64>,
    skip: Option<f64>,
}

impl Fields {
    /// The start of `seek_to`; `sent` whether the seek went, as a live
    /// stream's may not, and then whether it's a scrub.
    fn seek_to(&mut self, sent: Option<bool>) {
        self.step = None;
        self.skip = None;
        self.stepping_to = None;
        if let Some(scrub) = sent {
            self.scrubbing = scrub;
        }
    }

    fn seeking_to(&self, seeking: bool, position: f64) -> Option<f64> {
        let to = (self.step)
            .or(self.stepping_to)
            .or_else(|| seeking.then_some(position));
        match self.skip {
            Some(by) => Some(within(to.unwrap_or(position) + by)),
            None => to,
        }
    }
}

/// Media of 60 seconds.
fn within(time: f64) -> f64 {
    time.clamp(0.0, 60.0)
}

/// A time to step or skip to or by.
fn time(tc: &TestCase) -> f64 {
    tc.draw(gs::floats::<f64>().min_value(-80.0).max_value(80.0))
}

struct Moves {
    fields: Fields,
    moving: Moving,
}

#[hegel::state_machine]
impl Moves {
    #[rule]
    fn play(&mut self, _: TestCase) {
        self.fields.stepping_to = None;
        self.moving.play();
    }

    #[rule]
    fn seek(&mut self, tc: TestCase) {
        let sent = tc.draw(gs::booleans());
        let scrub = tc.draw(gs::booleans());
        self.fields.seek_to(sent.then_some(scrub));
        self.moving.let_go();
        if sent {
            self.moving.sought(scrub);
        }
    }

    #[rule]
    fn step(&mut self, tc: TestCase) {
        let to = time(&tc);
        let seeking = tc.draw(gs::booleans());
        let steps_on = tc.draw(gs::booleans());
        let sent = tc.draw(gs::booleans());
        let fields = &mut self.fields;
        fields.skip = None;
        let went = if seeking || fields.stepping_to.is_some() {
            fields.step = Some(to);
            Go::Stay
        } else if steps_on && !fields.scrubbing {
            fields.step = None;
            fields.stepping_to = Some(to);
            Go::StepOn(to)
        } else {
            fields.seek_to(sent.then_some(false));
            Go::Seek(to)
        };
        let go = self.moving.step(to, seeking, steps_on);
        assert_eq!(go, went);
        if let Go::Seek(_) = go
            && sent
        {
            self.moving.sought(false);
        }
    }

    #[rule]
    fn skip(&mut self, tc: TestCase) {
        let by = time(&tc);
        let seeking = tc.draw(gs::booleans());
        let sent = tc.draw(gs::booleans());
        let went = if self.fields.seeking_to(seeking, 0.0).is_some() {
            self.fields.skip = Some(self.fields.skip.unwrap_or(0.0) + by);
            Go::Stay
        } else {
            self.fields.seek_to(sent.then_some(false));
            Go::Skip(by)
        };
        let go = self.moving.skip(by, seeking);
        assert_eq!(go, went);
        if let Go::Skip(_) = go
            && sent
        {
            self.moving.sought(false);
        }
    }

    #[rule]
    fn catch_up_live(&mut self, _: TestCase) {
        self.fields.step = None;
        self.moving.caught_up();
    }

    /// A tick: whether a seek was on its way as it began, and after each
    /// that goes; whether the frame a step on goes to shows; whether it can
    /// step on to where the step waiting goes; and whether the seeks sent
    /// went.
    #[rule]
    fn tick(&mut self, tc: TestCase) {
        let seeking: Vec<bool> = (0..3).map(|_| tc.draw(gs::booleans())).collect();
        let stepped = tc.draw(gs::booleans());
        let steps_on = tc.draw(gs::booleans());
        let sent = tc.draw(gs::booleans());

        let fields = &mut self.fields;
        let mut went = Vec::new();
        let waited = seeking[0] || fields.stepping_to.is_some();
        if fields.stepping_to.is_some() && stepped {
            fields.stepping_to = None;
        }
        let mut now = 1;
        if let Some(time) =
            (fields.step).filter(|_| !waited && !seeking[now] && fields.stepping_to.is_none())
        {
            fields.step = None;
            let skip = fields.skip.take();
            if steps_on && !fields.scrubbing {
                fields.stepping_to = Some(time);
                went.push(Go::StepOn(time));
            } else {
                fields.seek_to(sent.then_some(false));
                went.push(Go::Seek(time));
            }
            fields.skip = skip;
            now += 1;
        }
        if let Some(by) = (fields.skip).filter(|_| {
            !waited && !seeking[now] && fields.step.is_none() && fields.stepping_to.is_none()
        }) {
            fields.skip = None;
            if by.abs() > 1e-9 {
                fields.seek_to(sent.then_some(false));
                went.push(Go::Skip(by));
            }
        }

        let waited = self.moving.waits(seeking[0]);
        if self.moving.stepping_to().is_some() && stepped {
            self.moving.stepped();
        }
        let mut gone = Vec::new();
        let mut now = 1;
        loop {
            let steps_on = steps_on && self.moving.next_step().is_some();
            let Some(go) = self.moving.due(waited, seeking[now.min(2)], steps_on) else {
                break;
            };
            match go {
                Go::Stay => {}
                Go::StepOn(_) => gone.push(go),
                Go::Seek(_) | Go::Skip(_) => {
                    gone.push(go);
                    if sent {
                        self.moving.sought(false);
                    }
                }
            }
            assert!(gone.len() <= 2, "{gone:?}");
            now += 1;
        }
        assert_eq!(gone, went);
    }

    #[invariant]
    fn moves_as_the_fields_did(&self, _: TestCase) {
        let (fields, moving) = (&self.fields, &self.moving);
        assert_eq!(
            moving.is_scrubbing(),
            fields.scrubbing,
            "{fields:?} {moving:?}"
        );
        assert_eq!(
            moving.stepping_to(),
            fields.stepping_to,
            "{fields:?} {moving:?}"
        );
        assert_eq!(moving.next_step(), fields.step, "{fields:?} {moving:?}");
        assert_eq!(moving.skips_wait(), fields.skip.is_some());
        for seeking in [false, true] {
            assert_eq!(
                moving.seeking_to(seeking, 7.0, within),
                fields.seeking_to(seeking, 7.0),
                "{fields:?} {moving:?}"
            );
            assert_eq!(
                moving.is_on_its_way(seeking),
                fields.seeking_to(seeking, 7.0).is_some()
            );
            assert_eq!(
                moving.waits(seeking),
                seeking || fields.stepping_to.is_some()
            );
        }
        let still = !fields.scrubbing
            && fields.step.is_none()
            && fields.stepping_to.is_none()
            && fields.skip.is_none();
        assert_eq!(moving.is_still(), still);
        let moves_on = fields.scrubbing || fields.step.is_some() || fields.stepping_to.is_some();
        assert_eq!(moving.moves_on(), moves_on);
    }

    #[invariant]
    fn never_steps_on_from_a_scrub(&self, _: TestCase) {
        assert!(!(self.moving.is_scrubbing() && self.moving.stepping_to().is_some()));
    }
}

/// Played, paused, sought, scrubbed, stepped, skipped and ticked in any
/// order, as its seeks land or not, a live stream's sent or not: it moves
/// as the loose fields it took the place of did, asks for each step on,
/// seek and skip they did, and never steps on from a scrub.
#[hegel::test]
fn moves_as_the_fields_it_took_the_place_of_did(tc: TestCase) {
    hegel::stateful::machine(Moves {
        fields: Fields::default(),
        moving: Moving::default(),
    })
    .run(tc);
}
