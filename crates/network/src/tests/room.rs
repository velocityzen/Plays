use super::*;

/// One at an address, last heard from then.
struct One(IpAddr, usize);

impl Heard for One {
    type Last = usize;

    fn last(&self) -> usize {
        self.1
    }

    fn is_at(&self, ip: IpAddr) -> bool {
        self.0 == ip
    }
}

fn ip(n: usize) -> IpAddr {
    [10, 0, (n / 256) as u8, (n % 256) as u8].into()
}

/// `count` of them, each at an address of its own, the first heard from
/// longest ago.
fn kept(count: usize) -> HashMap<String, One> {
    (0..count).map(|n| (n.to_string(), One(ip(n), n))).collect()
}

#[test]
fn the_one_heard_from_longest_ago_makes_room_once_as_many_as_may_be_are_kept() {
    let new = [ip(9999)];
    assert_eq!(room(&HashMap::<String, One>::new(), &new), Room::Free);
    assert_eq!(room(&kept(MAX_KEPT - 1), &new), Room::Free);
    let mut full = kept(MAX_KEPT);
    assert_eq!(room(&full, &new), Room::Of("0".into()));
    // Heard from again.
    full.get_mut("0").unwrap().1 = MAX_KEPT;
    assert_eq!(room(&full, &new), Room::Of("1".into()));
}

#[test]
fn an_address_with_as_many_as_may_be_has_no_room_and_others_do() {
    let mut kept = kept(1);
    let crowded = ip(9999);
    let mut add = |n: usize| kept.insert(format!("crowd {n}"), One(crowded, n));
    for n in 1..MAX_PER_ADDRESS {
        add(n);
    }
    add(MAX_PER_ADDRESS);
    assert_eq!(room(&kept, &[ip(1), crowded]), Room::None(crowded));
    assert_eq!(room(&kept, &[ip(0), ip(1)]), Room::Free, "elsewhere");
    assert_eq!(room(&kept, &[]), Room::Free, "at none that counts");
    kept.remove("crowd 1");
    assert_eq!(room(&kept, &[crowded]), Room::Free, "one gone");
}
