use std::collections::HashSet;

use hegel::TestCase;
use hegel::generators as gs;

use super::tests::{Named, record};
use super::*;
use crate::room::{MAX_KEPT, MAX_PER_ADDRESS};

/// The most records resolved at once: twice the most kept at one address.
const NAMES: usize = 2 * MAX_PER_ADDRESS;

/// A directory as records are resolved, again or at other addresses,
/// removed, and sent without end at made-up addresses, and how many
/// devices its news says there are.
struct Browsing {
    directory: Directory<Named>,
    devices: usize,
    /// The records sent without end so far.
    sent: usize,
}

impl Browsing {
    /// Take in what `found` says.
    fn heard(&mut self, found: Vec<Found<String>>) {
        for found in found {
            match found {
                Found::Added(_) => self.devices += 1,
                Found::Removed(_) => self.devices -= 1,
                Found::Changed(_) => {}
            }
        }
    }

    /// Whether `fullname`'s record would have to be left out at
    /// `addresses`, as the most are at one of them already.
    fn crowded(&self, service: usize, fullname: &str, addresses: &[IpAddr]) -> bool {
        let records = &self.directory.records[service];
        !records.contains_key(fullname)
            && addresses.iter().any(|ip| {
                records
                    .values()
                    .filter(|kept| kept.record.addresses.contains(ip))
                    .count()
                    >= MAX_PER_ADDRESS
            })
    }
}

#[hegel::state_machine]
impl Browsing {
    /// A run of a device's records, named one after another, at one of
    /// two addresses: as many as twice the most at one, so that it can be
    /// crowded.
    #[rule]
    fn resolve(&mut self, tc: TestCase) {
        let service = tc.draw(gs::integers::<usize>().max_value(1));
        let first = tc.draw(gs::integers::<usize>().max_value(NAMES));
        let count = tc.draw(gs::integers::<usize>().min_value(1).max_value(NAMES));
        let id = tc.draw(gs::integers::<u8>().max_value(7));
        let at = tc.draw(gs::integers::<u8>().max_value(1));
        for n in first..first + count {
            let mut record = record(&id.to_string(), &format!("device {n}"));
            record.addresses = vec![IpAddr::from([192, 168, 1, at])];
            let fullname = format!("{n}.{service}");
            let crowded = self.crowded(service, &fullname, &record.addresses);
            let found = self.directory.resolved(service, fullname.clone(), record);
            self.heard(found);
            // Kept, however many others are, unless where it is is crowded.
            assert_eq!(
                self.directory.records[service].contains_key(&fullname),
                !crowded
            );
        }
    }

    #[rule]
    fn remove(&mut self, tc: TestCase) {
        let service = tc.draw(gs::integers::<usize>().max_value(1));
        let n = tc.draw(gs::integers::<usize>().max_value(2 * NAMES));
        let found = self.directory.removed(service, &format!("{n}.{service}"));
        self.heard(found);
    }

    /// Records sent at made-up addresses, a device's each, as many as are
    /// kept or more: the same again, or new.
    #[rule]
    fn flood(&mut self, tc: TestCase) {
        let service = tc.draw(gs::integers::<usize>().max_value(1));
        let again = tc.draw(gs::booleans());
        let count = tc.draw(
            gs::integers::<usize>()
                .min_value(MAX_KEPT)
                .max_value(MAX_KEPT + 64),
        );
        let from = if again { 0 } else { self.sent };
        for n in from..from + count {
            let name = format!("flood {n}");
            let mut record = record(&name, &name);
            record.addresses = vec![IpAddr::from([10, (n >> 16) as u8, (n >> 8) as u8, n as u8])];
            let found = self
                .directory
                .resolved(service, format!("{name}.{service}"), record);
            self.heard(found);
        }
        self.sent = self.sent.max(from + count);
    }

    #[invariant]
    fn keeps_the_most_at_most(&self, _: TestCase) {
        for records in &self.directory.records {
            assert!(records.len() <= MAX_KEPT, "{}", records.len());
        }
    }

    #[invariant]
    fn its_news_says_its_devices(&self, _: TestCase) {
        let devices = self.directory.devices();
        assert_eq!(devices.len(), self.devices);
        let ids: HashSet<String> = self.directory.devices.keys().cloned().collect();
        assert_eq!(ids.len(), devices.len());
    }
}

/// Records resolved, removed and sent without end in any order: a record
/// just resolved is kept but where its address is crowded, the most kept
/// are kept at most, and what's said is found is what's there.
#[hegel::test]
fn a_record_just_resolved_is_kept_however_many_others_are_sent(tc: TestCase) {
    let browsing = Browsing {
        directory: Directory::default(),
        devices: 0,
        sent: 0,
    };
    hegel::stateful::machine(browsing).run(tc);
}

/// A TXT key: often one mDNS carries, else any text.
#[hegel::composite]
fn txt_key(tc: &TestCase) -> String {
    tc.draw(hegel::one_of!(
        gs::from_regex("[ -<>-~]{1,12}").fullmatch(true),
        gs::text().max_size(6),
    ))
}

/// A value, often about as long as a TXT entry can be.
#[hegel::composite]
fn txt_value(tc: &TestCase) -> String {
    let length = tc.draw(hegel::one_of!(
        gs::sampled_from(vec![0usize, 240, 250, 253, 254, 255]),
        gs::integers::<usize>().max_value(300),
    ));
    "v".repeat(length)
}

/// A TXT record is taken whole, as it was given, or refused: never cut
/// short, nor one of two entries of a key left out.
#[hegel::test]
fn a_txt_record_is_taken_whole_or_refused(tc: TestCase) {
    let txt = tc.draw(gs::vecs(hegel::tuples!(txt_key(), txt_value())).max_size(4));
    let given: Vec<(&str, &str)> = txt.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let carried = |key: &str, value: &str| {
        !key.is_empty()
            && key.bytes().all(|b| (0x20..0x7f).contains(&b) && b != b'=')
            && key.len() + 1 + value.len() <= 255
    };
    let keys: HashSet<String> = txt.iter().map(|(k, _)| k.to_ascii_lowercase()).collect();
    let takes = txt.iter().all(|(k, v)| carried(k, v)) && keys.len() == txt.len();
    match checked(&given) {
        Ok(taken) => {
            assert!(takes, "{txt:?}");
            assert_eq!(taken, txt);
        }
        Err(AdvertError::Txt(_)) => assert!(!takes, "{txt:?}"),
        Err(err) => panic!("{err}"),
    }
}
