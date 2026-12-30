use std::collections::{BTreeMap, HashSet};

use hegel::TestCase;
use hegel::generators as gs;

use super::tests::{Tv, tv};
use super::*;
use crate::events::{Events, Receiver, events};

/// A search as devices come, move and go, and a reader of its news, who
/// reads it now and then, some of it or all.
struct Searching {
    there: BTreeMap<String, Tv>,
    events: Events<Found<Tv>>,
    receiver: Receiver<Found<Tv>>,
    list: Devices<Tv>,
}

impl Searching {
    /// The devices the reader has listed, and those there now.
    fn known(&self) -> usize {
        let ids = self.list.iter().map(|device| device.id.as_str());
        ids.chain(self.there.keys().map(String::as_str))
            .collect::<HashSet<_>>()
            .len()
    }
}

#[hegel::state_machine]
impl Searching {
    #[rule]
    fn is_heard_of(&mut self, tc: TestCase) {
        let id = tc.draw(gs::integers::<u8>().max_value(5)).to_string();
        let device = tv(&id, tc.draw(gs::integers::<u8>()));
        let found = match self.there.insert(id, device.clone()) {
            Some(_) => Found::Changed(device),
            None => Found::Added(device),
        };
        assert!(self.events.tell(found));
    }

    #[rule]
    fn leaves(&mut self, tc: TestCase) {
        let id = tc.draw(gs::integers::<u8>().max_value(5)).to_string();
        if let Some(device) = self.there.remove(&id) {
            assert!(self.events.tell(Found::Removed(device)));
        }
    }

    #[rule]
    fn is_read(&mut self, tc: TestCase) {
        let most = self.known();
        let some = tc.draw(gs::integers::<usize>().max_value(8));
        for read in 0..some {
            match self.receiver.try_recv() {
                Ok(found) => {
                    assert!(read < most, "one for each device at the most");
                    self.list.take(found);
                }
                Err(_) => break,
            }
        }
    }

    /// All read, what's listed is what's there.
    #[rule]
    fn is_read_to_the_end(&mut self, _: TestCase) {
        while let Ok(found) = self.receiver.try_recv() {
            self.list.take(found);
        }
        let listed: Vec<&Tv> = self.list.iter().collect();
        assert_eq!(listed, self.there.values().collect::<Vec<_>>());
    }
}

/// However late its news is read, and however it's joined meanwhile, a list
/// kept from it comes to be the search's own.
#[hegel::test]
fn a_list_kept_from_the_news_is_the_searchs_own(tc: TestCase) {
    let (events, receiver) = events();
    let searching = Searching {
        there: BTreeMap::new(),
        events,
        receiver,
        list: Devices::default(),
    };
    hegel::stateful::machine(searching).run(tc);
}
