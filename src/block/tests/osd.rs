use super::*;

fn reel(count: usize, at: usize, ends: bool) -> Reel {
    let rows = (0..count)
        .map(|row| ReelRow::named(row.to_string()))
        .collect();
    if ends {
        Reel::ended(rows, at, Roll::Still)
    } else {
        Reel::round(rows, at, Roll::Still)
    }
}

fn label(reel: &Reel, offset: isize) -> Option<&str> {
    reel.row(offset).map(|row| row.label.as_str())
}

/// A reel goes round from its last row to its first, and back.
#[test]
fn a_reel_goes_round() {
    let round = reel(4, 0, false);
    assert_eq!(label(&round, 0), Some("0"));
    assert_eq!(label(&round, -1), Some("3"));
    assert_eq!(label(&round, -2), Some("2"));
    assert_eq!(label(&round, 5), Some("1"));
    assert_eq!(label(&reel(0, 0, false), 1), None);
}

/// One with ends has nothing past them.
#[test]
fn a_reel_with_ends_stops_at_them() {
    let first = reel(4, 0, true);
    assert_eq!(label(&first, 0), Some("0"));
    assert_eq!(label(&first, -1), None);
    assert_eq!(label(&first, 1), Some("1"));
    let last = reel(4, 3, true);
    assert_eq!(label(&last, 1), None);
    assert_eq!(label(&last, -2), Some("1"));
}

#[test]
fn rolls_back_or_on() {
    assert_eq!(Roll::going(true), Roll::Back);
    assert_eq!(Roll::going(false), Roll::Forward);
}
