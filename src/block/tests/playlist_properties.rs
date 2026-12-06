use std::path::PathBuf;

use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// Names its files may have, some in it twice, and one never in it.
const NAMES: [&str; 4] = ["a.mkv", "b.mkv", "c.mkv", "d.mkv"];

fn file(name: &str) -> Source {
    Source::File(PathBuf::from("/media").join(name))
}

/// A playlist as it's looked through, stepped through and gone about in,
/// and where in it the one playing should be.
struct Played {
    list: Playlist,
    sources: Vec<Source>,
    at: usize,
}

impl Played {
    /// Where the one before (`-1`) or after (`1`) is, if there is.
    fn beside(&self, direction: i32) -> Option<usize> {
        let at = self.at.checked_add_signed(direction as isize)?;
        (at < self.sources.len()).then_some(at)
    }
}

#[hegel::state_machine]
impl Played {
    #[rule]
    fn look(&mut self, tc: TestCase) {
        let direction = tc.draw(gs::sampled_from(vec![-1, 1]));
        let beside = self.beside(direction).map(|at| &self.sources[at]);
        assert_eq!(self.list.beside(direction), beside, "{direction}");
    }

    #[rule]
    fn step(&mut self, tc: TestCase) {
        let direction = tc.draw(gs::sampled_from(vec![-1, 1]));
        let beside = self.beside(direction);
        let stepped = self.list.step(direction);
        assert_eq!(
            stepped.as_ref(),
            beside.map(|at| &self.sources[at]),
            "{direction}"
        );
        self.at = beside.unwrap_or(self.at);
    }

    #[rule]
    fn go_to(&mut self, tc: TestCase) {
        let source = file(tc.draw(gs::sampled_from(NAMES.to_vec())));
        let first = self.sources.iter().position(|s| *s == source);
        assert_eq!(self.list.go_to(&source), first.is_some());
        self.at = first.unwrap_or(self.at);
    }

    #[invariant]
    fn counts_where_it_is(&self, _: TestCase) {
        let counter = format!("{} of {}", self.at + 1, self.sources.len());
        assert_eq!(self.list.counter(), counter);
    }
}

/// Looked through, stepped through and gone about in in any order, it
/// plays the file before or after, or where one first is, and no further.
#[hegel::test]
fn steps_and_goes_to_in_any_order_land_where_they_say(tc: TestCase) {
    let names = gs::sampled_from(NAMES[..3].to_vec());
    let sources: Vec<Source> = tc
        .draw(gs::vecs(names).min_size(2).max_size(6))
        .into_iter()
        .map(file)
        .collect();
    let list = Playlist::new(sources.clone()).expect("two files or more");
    hegel::stateful::machine(Played {
        list,
        sources,
        at: 0,
    })
    .run(tc);
}
