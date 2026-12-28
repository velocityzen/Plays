use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::player_window::float::Frame;

/// Any arrangement of `ids`, all of them, in any order.
fn arranged(tc: &TestCase, mut ids: Vec<EntityId>) -> Node {
    if ids.len() == 1 {
        return Node::Block(ids[0]);
    }
    let count = tc.draw(gs::integers::<usize>().min_value(2).max_value(ids.len()));
    let axis = match tc.draw(gs::booleans()) {
        true => Axis::Row,
        false => Axis::Column,
    };
    let mut parts = Vec::new();
    for left in (0..count).rev() {
        // One for each part after it at least.
        let most = ids.len() - left;
        let taken = match left {
            0 => most,
            _ => tc.draw(gs::integers::<usize>().min_value(1).max_value(most)),
        };
        let own = (0..taken)
            .map(|_| ids.remove(tc.draw(gs::integers::<usize>().max_value(ids.len() - 1))))
            .collect();
        parts.push(Part {
            share: share(tc),
            node: arranged(tc, own),
        });
    }
    Node::Split(axis, parts)
}

/// Any share there can be, not only those of a mouse.
fn share(tc: &TestCase) -> f32 {
    tc.draw(
        gs::floats::<f32>()
            .min_value(f32::MIN_POSITIVE)
            .max_value(f32::MAX),
    )
}

#[hegel::test]
fn any_arrangement_comes_back_as_it_was_saved(tc: TestCase) {
    let count = tc.draw(gs::integers::<u64>().min_value(1).max_value(12));
    let ids: Vec<EntityId> = (1..=count).map(EntityId::from).collect();
    let node = arranged(&tc, ids.clone());
    let saved = steps(&node, &|id| ids.iter().position(|&other| other == id)).unwrap();
    let text = serde_json::to_string(&saved).unwrap();
    let read: Vec<Step> = serde_json::from_str(&text).unwrap();
    // The blocks are new in the next launch.
    let new: Vec<EntityId> = (1..=count).map(|id| EntityId::from(id + 100)).collect();
    let back = arrangement(&read, &new).expect("an arrangement");
    let as_new = |id: EntityId| new.iter().position(|&other| other == id);
    assert_eq!(steps(&back, &as_new), Some(saved), "{text}");
    assert_eq!(arrangement(&read, &ids), Some(node), "{text}");
}

/// A file can have anything in it. What is taken has each block at most once.
#[hegel::test]
fn any_list_is_an_arrangement_or_is_not_taken(tc: TestCase) {
    let count = tc.draw(gs::integers::<u64>().max_value(4));
    let ids: Vec<EntityId> = (1..=count).map(EntityId::from).collect();
    let shares = |tc: &TestCase| {
        let count = tc.draw(gs::integers::<usize>().max_value(3));
        (0..count).map(|_| tc.draw(gs::floats::<f32>())).collect()
    };
    let steps: Vec<Step> = (0..tc.draw(gs::integers::<usize>().max_value(8)))
        .map(|_| match tc.draw(gs::integers::<u8>().max_value(2)) {
            0 => Step::Row(shares(&tc)),
            1 => Step::Column(shares(&tc)),
            _ => Step::Block(tc.draw(gs::integers::<usize>().max_value(5))),
        })
        .collect();
    let Some(node) = arrangement(&steps, &ids) else {
        return;
    };
    let mut blocks = node.blocks();
    assert!(blocks.iter().all(|id| ids.contains(id)));
    let all = blocks.len();
    blocks.sort();
    blocks.dedup();
    assert_eq!(blocks.len(), all, "each once");
    let again = super::steps(&node, &|id| ids.iter().position(|&other| other == id));
    assert_eq!(again, Some(steps));
}

#[hegel::test]
fn any_frame_of_a_floating_block_comes_back_as_it_was_saved(tc: TestCase) {
    let percent = |tc: &TestCase| tc.draw(gs::floats::<f64>().min_value(0.).max_value(100.));
    let frame = Frame {
        x: percent(&tc),
        y: percent(&tc),
        width: percent(&tc),
        height: tc.draw(gs::booleans()).then(|| percent(&tc)),
    };
    let text = serde_json::to_string(&frame).unwrap();
    let read: Frame = serde_json::from_str(&text).unwrap();
    assert_eq!(read, frame, "{text}");
    assert_eq!(read.in_range(), frame);
}
