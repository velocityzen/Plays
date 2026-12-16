use super::*;

fn named(ids: &[u32], labels: &[Option<&'static str>]) -> Vec<Named<'static>> {
    ids.iter()
        .zip(labels)
        .map(|(&id, &label)| Named {
            id: Id::of(id),
            label,
        })
        .collect()
}

#[test]
fn names_by_id_then_label_then_position_then_the_end_of_the_id() {
    let among = named(
        &[0x1111_aaaa, 0x2222_bbbb, 0x3333_cccc, 0x4444_dddd],
        &[Some("left"), None, Some("2"), Some("2222bbbb")],
    );
    let positions = [0, 1, 2, 3];
    let pick = |name| pick("block", name, &among, &positions);
    assert_eq!(pick("2222bbbb"), Ok(1), "by id, before a label");
    assert_eq!(pick("left"), Ok(0), "by label");
    assert_eq!(pick("2"), Ok(2), "a label before a position");
    assert_eq!(pick("1"), Ok(0), "by position, from 1");
    assert_eq!(pick("3"), Ok(2));
    assert_eq!(pick("cccc"), Ok(2), "by the end of its id");
    assert_eq!(pick("BBB"), Ok(1), "in either case");
    assert_eq!(pick(" left "), Ok(0), "spaces aside");
    assert_eq!(pick("5"), Err(Error::not_found("block", "5")));
    assert_eq!(pick("eeee"), Err(Error::not_found("block", "eeee")));
    assert_eq!(pick(""), Err(Error::not_found("block", "with no name")));

    // By position alone, as ⌥⌘1 to ⌥⌘9 name windows.
    assert_eq!(pick("#2"), Ok(1), "not the one labeled 2");
    assert_eq!(pick(" #4 "), Ok(3));
    assert_eq!(
        pick("#5"),
        Err(Error::not_found("block", "#5")),
        "none fifth"
    );
    assert_eq!(
        pick("#dddd"),
        Err(Error::not_found("block", "#dddd")),
        "not by the end of an id"
    );
    assert_eq!(pick("#0"), Err(Error::not_found("block", "#0")));
    assert_eq!(pick("#"), Err(Error::not_found("block", "#")));
    assert_eq!(
        super::pick("block", "#1", &among, &[2, 3]),
        Ok(2),
        "counting only those given"
    );
}

#[test]
fn a_name_that_could_be_several_lists_them() {
    let among = named(
        &[0x1111_00a1, 0x2222_00a1, 0x3333_00b1],
        &[Some("news"), Some("news"), None],
    );
    let positions = [0, 1, 2];
    assert_eq!(
        pick("block", "a1", &among, &positions),
        Err(Error::Ambiguous {
            what: "block".into(),
            name: "a1".into(),
            matches: vec!["111100a1".into(), "222200a1".into()],
        })
    );
    assert_eq!(
        pick("window", "news", &among, &positions),
        Err(Error::Ambiguous {
            what: "window".into(),
            name: "news".into(),
            matches: vec!["111100a1".into(), "222200a1".into()],
        })
    );
    assert_eq!(pick("block", "b1", &among, &positions), Ok(2));
}

#[test]
fn positions_count_only_those_given() {
    // Every block, of which the window in front has the last two.
    let among = named(&[0x10, 0x20, 0x31], &[None, None, None]);
    assert_eq!(pick("block", "1", &among, &[1, 2]), Ok(1));
    assert_eq!(pick("block", "2", &among, &[1, 2]), Ok(2));
    assert_eq!(pick("block", "00000010", &among, &[1, 2]), Ok(0), "by id");
    // Not a 31st there, nor the one whose id ends so: a number is a
    // position alone, as `plays -w 5` with three windows closes none.
    for number in ["31", "0", "3"] {
        assert_eq!(
            pick("block", number, &among, &[1, 2]),
            Err(Error::not_found("block", number)),
            "{number}"
        );
    }
    // The end of an id that isn't a number alone still names it.
    let among = named(&[0x10, 0x20, 0x3a], &[None, None, None]);
    assert_eq!(pick("block", "3a", &among, &[1, 2]), Ok(2));
}
