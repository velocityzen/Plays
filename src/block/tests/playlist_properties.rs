use std::path::PathBuf;

use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// Names its files may have, some in it twice, and one never in it.
const NAMES: [&str; 4] = ["a.mkv", "b.mkv", "c.mkv", "d.mkv"];

fn file(name: &str) -> Source {
    Source::File(PathBuf::from("/media").join(name))
}

/// A row of a playlist as its window lists it: a file in it, or the one
/// playing once it's taken out, where it was.
#[derive(Clone, Debug, PartialEq)]
enum Row {
    In(Source),
    TakenOut,
}

/// A playlist as it's looked through, stepped through, gone about in and
/// changed, and the rows it should have: the one playing at `playing`.
struct Played {
    list: Playlist,
    rows: Vec<Row>,
    playing: usize,
}

impl Played {
    /// What should be in it, in order.
    fn sources(&self) -> Vec<Source> {
        (self.rows.iter())
            .filter_map(|row| match row {
                Row::In(source) => Some(source.clone()),
                Row::TakenOut => None,
            })
            .collect()
    }

    /// How many of those in it are before `row`.
    fn in_before(&self, row: usize) -> usize {
        (self.rows[..row].iter())
            .filter(|row| matches!(row, Row::In(_)))
            .count()
    }

    /// The row of the one at `at` in it, or past the last row.
    fn row_of(&self, at: usize) -> usize {
        (0..self.rows.len())
            .filter(|&row| matches!(self.rows[row], Row::In(_)))
            .nth(at)
            .unwrap_or(self.rows.len())
    }

    /// Where the one before (`-1`) or after (`1`) the one playing is in
    /// it, if there is.
    fn beside(&self, direction: i32) -> Option<usize> {
        let rows = self.rows.iter().enumerate();
        let row = if direction < 0 {
            rows.take(self.playing)
                .rfind(|(_, row)| matches!(row, Row::In(_)))
        } else {
            rows.skip(self.playing + 1)
                .find(|(_, row)| matches!(row, Row::In(_)))
        }?;
        Some(self.in_before(row.0))
    }

    /// Play the one at `at` in it: one taken out goes.
    fn play(&mut self, at: usize) {
        let row = self.row_of(at);
        if self.rows[self.playing] == Row::TakenOut {
            self.rows.remove(self.playing);
            self.playing = if row > self.playing { row - 1 } else { row };
        } else {
            self.playing = row;
        }
    }

    /// Some place in it, or one past its last.
    fn draw_at(&self, tc: &TestCase, past: usize) -> usize {
        tc.draw(gs::integers::<usize>().max_value(self.sources().len() + past))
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
        let count = self.sources().len();
        let places = gs::integers::<usize>().max_value(count);
        let from = tc.draw(gs::vecs(places).max_size(4));
        let to = self.draw_at(&tc, 1);
        let mut moved = from.clone();
        moved.sort_unstable();
        moved.dedup();
        let fits = !moved.is_empty() && moved.iter().all(|&at| at < count);
        let fits = fits && to + moved.len() <= count;
        assert_eq!(self.list.move_to(&from, to), fits, "{from:?} to {to}");
        if !fits {
            return;
        }
        // Out of their rows, then in together, in their order, before the
        // row of the one at `to`, as they are without them: past one
        // taken out right before that.
        let rows: Vec<usize> = moved.iter().map(|&at| self.row_of(at)).collect();
        let playing_among = rows.iter().position(|&row| row == self.playing);
        let mut taken = Vec::new();
        for &row in rows.iter().rev() {
            taken.push(self.rows.remove(row));
            self.playing -= usize::from(row < self.playing);
        }
        taken.reverse();
        let place = self.row_of(to);
        let count = taken.len();
        self.rows.splice(place..place, taken);
        match playing_among {
            Some(among) => self.playing = place + among,
            None => self.playing += count * usize::from(place <= self.playing),
        }
    }

    #[rule]
    fn insert(&mut self, tc: TestCase) {
        let at = self.draw_at(&tc, 2);
        let names = tc.draw(gs::vecs(gs::sampled_from(NAMES.to_vec())).max_size(3));
        let sources: Vec<Source> = names.into_iter().map(file).collect();
        self.list.insert(at, sources.clone());
        let place = self.row_of(at.min(self.sources().len()));
        let added = sources.len();
        self.rows
            .splice(place..place, sources.into_iter().map(Row::In));
        if place <= self.playing {
            self.playing += added;
        }
    }

    #[rule]
    fn remove(&mut self, tc: TestCase) {
        let count = self.sources().len();
        let places = gs::integers::<usize>().max_value(count);
        let at = tc.draw(gs::vecs(places).max_size(4));
        let mut removed = at.clone();
        removed.sort_unstable();
        removed.dedup();
        let all_in = !removed.is_empty() && removed.iter().all(|&at| at < count);
        assert_eq!(self.list.remove(&at), all_in, "{at:?}");
        if !all_in {
            return;
        }
        for &at in removed.iter().rev() {
            let row = self.row_of(at);
            if row == self.playing {
                self.rows[row] = Row::TakenOut;
            } else {
                self.rows.remove(row);
                self.playing -= usize::from(row < self.playing);
            }
        }
    }

    #[invariant]
    fn lists_what_it_should(&self, _: TestCase) {
        assert_eq!(self.list.sources(), self.sources());
    }

    #[invariant]
    fn has_the_one_playing_where_it_should(&self, _: TestCase) {
        let before = self.in_before(self.playing);
        let place = match self.rows[self.playing] {
            Row::In(_) => Place::In(before),
            Row::TakenOut => Place::After(before),
        };
        assert_eq!(self.list.place(), place);
        let counter = match place {
            Place::In(at) => format!("{} of {}", at + 1, self.sources().len()),
            Place::After(0) => format!("before 1 of {}", self.sources().len()),
            Place::After(before) => format!("after {before} of {}", self.sources().len()),
        };
        assert_eq!(self.list.counter(), counter);
    }

    #[invariant]
    fn says_nothing_with_the_one_playing_alone_or_none(&self, _: TestCase) {
        let alone = matches!(self.rows.as_slice(), [] | [Row::TakenOut] | [Row::In(_)]);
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
    hegel::stateful::machine(Played {
        list,
        rows: sources.into_iter().map(Row::In).collect(),
        playing: 0,
    })
    .run(tc);
}
