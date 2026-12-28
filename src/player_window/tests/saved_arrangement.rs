use serde_json::json;

use super::*;

fn ids(count: u64) -> Vec<EntityId> {
    (1..=count).map(EntityId::from).collect()
}

fn part(share: f32, node: Node) -> Part {
    Part { share, node }
}

fn saved(node: &Node, ids: &[EntityId]) -> Option<Vec<Step>> {
    steps(node, &|id| ids.iter().position(|&other| other == id))
}

#[test]
fn an_arrangement_is_saved_as_a_list_with_each_split_before_its_parts() {
    let ids = ids(3);
    let node = Node::Split(
        Axis::Row,
        vec![
            part(1., Node::Block(ids[2])),
            part(
                2.5,
                Node::Split(
                    Axis::Column,
                    vec![part(1., Node::Block(ids[0])), part(3., Node::Block(ids[1]))],
                ),
            ),
        ],
    );
    let steps = saved(&node, &ids).unwrap();
    assert_eq!(
        serde_json::to_value(&steps).unwrap(),
        json!([
            {"row": [1.0, 2.5]},
            {"block": 2},
            {"column": [1.0, 3.0]},
            {"block": 0},
            {"block": 1},
        ])
    );
    assert_eq!(arrangement(&steps, &ids), Some(node));
}

#[test]
fn an_arrangement_with_a_gap_or_a_block_not_saved_is_not_saved() {
    let ids = ids(2);
    let row = |node| {
        Node::Split(
            Axis::Row,
            vec![part(1., Node::Block(ids[0])), part(1., node)],
        )
    };
    assert_eq!(saved(&row(Node::Gap), &ids), None);
    assert_eq!(saved(&row(Node::Block(ids[1])), &ids[..1]), None);
}

#[test]
fn what_is_no_arrangement_of_the_blocks_is_not_taken() {
    let ids = ids(3);
    let block = Step::Block;
    let row = |shares: &[f32]| Step::Row(shares.to_vec());
    let wrong: &[(&str, Vec<Step>)] = &[
        ("nothing", vec![]),
        ("a block that is not there", vec![block(3)]),
        ("a block twice", vec![row(&[1., 1.]), block(0), block(0)]),
        ("a part too few", vec![row(&[1., 1.]), block(0)]),
        (
            "a part too many",
            vec![row(&[1., 1.]), block(0), block(1), block(2)],
        ),
        ("a split without parts", vec![row(&[])]),
        ("a split with one part", vec![row(&[1.]), block(0)]),
        ("no share", vec![row(&[0., 1.]), block(0), block(1)]),
        (
            "a negative share",
            vec![row(&[-1., 1.]), block(0), block(1)],
        ),
        (
            "an endless share",
            vec![row(&[f32::INFINITY, 1.]), block(0), block(1)],
        ),
        ("no number", vec![row(&[f32::NAN, 1.]), block(0), block(1)]),
    ];
    for (why, steps) in wrong {
        assert_eq!(arrangement(steps, &ids), None, "{why}");
    }
}

/// Many splits inside one another would need more stack than there is.
#[test]
fn a_file_of_endless_splits_is_not_taken() {
    let steps = vec![Step::Row(vec![1., 1.]); 1_000_000];
    assert_eq!(arrangement(&steps, &ids(3)), None);
}
