use hegel::TestCase;
use hegel::generators as gs;
use network::room::MAX_PER_ADDRESS;

use super::tests::{advert, device};
use super::*;

/// The renderers heard of as adverts are sent without end from made-up
/// addresses, as renderers are switched on later and heard from again,
/// and as time goes by; and how many its news says there are.
struct Hearing {
    directory: Directory,
    now: Instant,
    devices: usize,
    /// The adverts sent without end so far, and renderers switched on.
    sent: usize,
    switched_on: Vec<Advert>,
}

impl Hearing {
    fn heard(&mut self, found: impl IntoIterator<Item = Found>) {
        for found in found {
            match found {
                Found::Added(_) => self.devices += 1,
                Found::Removed(_) => self.devices -= 1,
                Found::Changed(_) => {}
            }
        }
    }

    /// `advert` heard now: its description read as `read` says, if it's
    /// asked for, and what's gone to make room taken in.
    fn alive(&mut self, advert: &Advert, read: Option<bool>) -> Option<String> {
        let asked = self.directory.alive(advert, self.now);
        let made_room = std::mem::take(&mut self.directory.made_room);
        self.heard(made_room);
        let (key, location) = asked?;
        let device = match read? {
            true => Ok(device(advert.udn.trim_start_matches("uuid:"))),
            false => Err(crate::Error::protocol("no")),
        };
        let found = self.directory.described(&key, &location, device);
        self.heard(found);
        Some(key)
    }
}

#[hegel::state_machine]
impl Hearing {
    /// As many adverts as are kept, or more: their descriptions not read,
    /// read, or left waiting. Each from a made-up address of its own; or
    /// all from one host, as often as it may be described, so that it can
    /// fill its share.
    #[rule]
    fn flood(&mut self, tc: TestCase) {
        let count = tc.draw(
            gs::integers::<usize>()
                .min_value(MAX_KEPT)
                .max_value(MAX_KEPT + 32),
        );
        let read = tc.draw(gs::optional(gs::booleans()));
        let one_host = tc.draw(gs::booleans());
        for n in self.sent..self.sent + count {
            let location = if one_host {
                self.now += MINUTE / DESCRIBED_A_MINUTE as u32;
                format!("http://172.16.0.1/dmr-{n}")
            } else {
                format!("http://10.{}.{}.{}/dmr", n >> 16, (n >> 8) % 256, n % 256)
            };
            let advert = Advert {
                location,
                ..advert(&format!("uuid:fake-{n}"), MEDIA_RENDERER)
            };
            self.alive(&advert, read);
        }
        self.sent += count;
    }

    /// A renderer switched on at an address of its own is described, and
    /// found, however many others are heard of.
    #[rule]
    fn switch_on(&mut self, _: TestCase) {
        let n = self.switched_on.len();
        let tv = Advert {
            location: format!("http://192.168.{}.{}/dmr", n / 256, n % 256),
            ..advert(&format!("uuid:tv-{n}"), MEDIA_RENDERER)
        };
        let key = self.alive(&tv, Some(true));
        assert_eq!(key.as_deref(), Some(tv.udn.as_str()));
        assert!(
            self.directory
                .devices()
                .iter()
                .any(|device| device.id == tv.udn)
        );
        self.switched_on.push(tv);
    }

    #[rule]
    fn hear_again(&mut self, tc: TestCase) {
        if self.switched_on.is_empty() {
            return;
        }
        let at = tc.draw(gs::integers::<usize>().max_value(self.switched_on.len() - 1));
        let tv = self.switched_on[at].clone();
        self.alive(&tv, Some(true));
    }

    #[rule]
    fn wait(&mut self, tc: TestCase) {
        let seconds = tc.draw(gs::integers::<u64>().max_value(120));
        self.now += Duration::from_secs(seconds);
        let found = self.directory.expire(self.now);
        self.heard(found);
    }

    #[invariant]
    fn keeps_the_most_at_most(&self, _: TestCase) {
        assert!(self.directory.entries.len() <= MAX_KEPT);
        assert!(self.directory.addresses.0.len() <= MAX_ADDRESSES);
        let mut at: HashMap<Option<IpAddr>, usize> = HashMap::new();
        for entry in self.directory.entries.values() {
            *at.entry(entry.from).or_default() += 1;
        }
        assert!(at.values().all(|&there| there <= MAX_PER_ADDRESS), "{at:?}");
    }

    #[invariant]
    fn its_news_says_its_renderers(&self, _: TestCase) {
        assert_eq!(self.directory.devices().len(), self.devices);
    }
}

/// Adverts sent without end, renderers switched on later and heard from
/// again, and time going by, in any order: each switched on is found, the
/// most kept are kept at most, and what's said is found is what's there.
#[hegel::test]
fn a_renderer_switched_on_is_found_however_many_adverts_are_sent(tc: TestCase) {
    let hearing = Hearing {
        directory: Directory::default(),
        now: Instant::now(),
        devices: 0,
        sent: 0,
        switched_on: Vec::new(),
    };
    hegel::stateful::machine(hearing).run(tc);
}
