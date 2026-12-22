use std::path::PathBuf;

use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// Names its files may have, some in it twice, and one never in it.
const NAMES: [&str; 4] = ["a.mkv", "b.mkv", "c.mkv", "d.mkv"];

fn file(name: &str) -> Source {
    Source::File(PathBuf::from("/media").join(name))
}

/// A playlist as it's looked through, stepped through, gone about in and
/// changed, and what it should have in it, in order, each with whether
/// it's the one playing: none is once that's taken out.
struct Played {
    list: Playlist,
    files: Vec<(Source, bool)>,
}

impl Played {
    /// What should be in it, in order.
    fn sources(&self) -> Vec<Source> {
        self.files
            .iter()
            .map(|(source, _)| source.clone())
            .collect()
    }

    /// Where the one playing should be in it.
    fn playing(&self) -> Option<usize> {
        self.files.iter().position(|(_, playing)| *playing)
    }

    /// Where the one before (`-1`) or after (`1`) the one playing is in
    /// it, if there is.
    fn beside(&self, direction: i32) -> Option<usize> {
        let beside = match self.playing() {
            Some(at) => at as i32 + direction,
            // Its first is after one out of it, and none before.
            None => direction.min(0),
        };
        (0..self.files.len()).find(|&at| at as i32 == beside)
    }

    /// Play the one at `at` in it.
    fn play(&mut self, at: usize) {
        for (place, (_, playing)) in self.files.iter_mut().enumerate() {
            *playing = place == at;
        }
    }

    /// Some place in it, or one past its last.
    fn draw_at(&self, tc: &TestCase, past: usize) -> usize {
        tc.draw(gs::integers::<usize>().max_value(self.files.len() + past))
    }

    /// `places` in order, each once, where there are some, all in it.
    fn all_in_it(&self, places: &[usize]) -> Option<Vec<usize>> {
        let mut places = places.to_vec();
        places.sort_unstable();
        places.dedup();
        let all = !places.is_empty() && places.iter().all(|&at| at < self.files.len());
        all.then_some(places)
    }

    /// Take the ones at `places`, in order, each once, out of it.
    fn take(&mut self, places: &[usize]) -> Vec<(Source, bool)> {
        let mut taken: Vec<_> = (places.iter().rev())
            .map(|&at| self.files.remove(at))
            .collect();
        taken.reverse();
        taken
    }
}

#[hegel::state_machine]
impl Played {
    #[rule]
    fn look(&mut self, tc: TestCase) {
        let direction = tc.draw(gs::sampled_from(vec![-1, 1]));
        let beside = self.beside(direction).map(|at| self.sources()[at].clone());
        assert_eq!(self.list.beside(direction), beside.as_ref(), "{direction}");
    }

    #[rule]
    fn step(&mut self, tc: TestCase) {
        let direction = tc.draw(gs::sampled_from(vec![-1, 1]));
        let beside = self.beside(direction);
        let sources = self.sources();
        let stepped = self.list.step(direction);
        assert_eq!(stepped, beside.map(|at| sources[at].clone()), "{direction}");
        if let Some(at) = beside {
            self.play(at);
        }
    }

    #[rule]
    fn go_to(&mut self, tc: TestCase) {
        let source = file(tc.draw(gs::sampled_from(NAMES.to_vec())));
        let first = self.sources().iter().position(|s| *s == source);
        assert_eq!(self.list.go_to(&source), first.is_some());
        if let Some(at) = first {
            self.play(at);
        }
    }

    #[rule]
    fn pick(&mut self, tc: TestCase) {
        let at = self.draw_at(&tc, 1);
        let picked = self.sources().get(at).cloned();
        assert_eq!(self.list.play(at), picked, "{at}");
        if picked.is_some() {
            self.play(at);
        }
    }

    #[rule]
    fn move_some(&mut self, tc: TestCase) {
        let count = self.files.len();
        let places = gs::integers::<usize>().max_value(count);
        let from = tc.draw(gs::vecs(places).max_size(4));
        let to = self.draw_at(&tc, 1);
        let moved = (self.all_in_it(&from)).filter(|moved| to + moved.len() <= count);
        let fits = moved.is_some();
        assert_eq!(self.list.move_to(&from, to), fits, "{from:?} to {to}");
        if let Some(moved) = moved {
            let taken = self.take(&moved);
            self.files.splice(to..to, taken);
        }
    }

    #[rule]
    fn insert(&mut self, tc: TestCase) {
        let at = self.draw_at(&tc, 2);
        let names = tc.draw(gs::vecs(gs::sampled_from(NAMES.to_vec())).max_size(3));
        let sources: Vec<Source> = names.into_iter().map(file).collect();
        self.list.insert(at, sources.clone());
        let at = at.min(self.files.len());
        let added = sources.into_iter().map(|source| (source, false));
        self.files.splice(at..at, added);
    }

    #[rule]
    fn remove(&mut self, tc: TestCase) {
        let places = gs::integers::<usize>().max_value(self.files.len());
        let at = tc.draw(gs::vecs(places).max_size(4));
        let removed = self.all_in_it(&at);
        assert_eq!(self.list.remove(&at), removed.is_some(), "{at:?}");
        if let Some(removed) = removed {
            self.take(&removed);
        }
    }

    #[invariant]
    fn lists_what_it_should(&self, _: TestCase) {
        assert_eq!(self.list.sources(), self.sources());
    }

    #[invariant]
    fn has_the_one_playing_where_it_should(&self, _: TestCase) {
        let count = self.files.len();
        let (place, counter) = match self.playing() {
            Some(at) => (Place::In(at), format!("{} of {count}", at + 1)),
            None => (Place::Out, format!("before 1 of {count}")),
        };
        assert_eq!(self.list.place(), place);
        assert_eq!(self.list.counter(), counter);
    }

    #[invariant]
    fn says_nothing_with_the_one_playing_alone_or_none(&self, _: TestCase) {
        let alone = matches!(self.files.as_slice(), [] | [(_, true)]);
        assert_eq!(self.list.says_nothing(), alone);
    }
}

/// Looked through, stepped through, gone about in, picked from, its files
/// moved, added and taken out, the one playing too, in any order: it lists
/// what it should, has the one playing where it should, and plays the one
/// before or after it, and no further.
#[hegel::test]
fn edits_and_steps_in_any_order_keep_its_files_and_the_one_playing(tc: TestCase) {
    let names = gs::sampled_from(NAMES[..3].to_vec());
    let sources: Vec<Source> = tc
        .draw(gs::vecs(names).max_size(6))
        .into_iter()
        .map(file)
        .collect();
    let Some(list) = Playlist::new(sources.clone()) else {
        // None of fewer than two.
        assert!(sources.len() < 2, "{sources:?}");
        return;
    };
    assert!(sources.len() >= 2, "a list of {sources:?}");
    let files = (sources.into_iter().enumerate())
        .map(|(at, source)| (source, at == 0))
        .collect();
    hegel::stateful::machine(Played { list, files }).run(tc);
}
