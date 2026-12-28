//! The arrangement of a window as it is saved in a file.
//!
//! An arrangement is a tree ([`Node`]). It is saved as a list, because readers
//! of JSON limit how deep a value can be. Each split comes before its parts,
//! and the parts follow in order. Blocks have no name that is the same in the
//! next launch, so each one is the index of the block in its window.

use gpui::EntityId;
use serde::{Deserialize, Serialize};

use super::arrangement::{Axis, Node, Part};

/// A part of an arrangement, in the order in which it is saved.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// The block with this index.
    Block(usize),
    /// A split into parts side by side, with their shares of the width. As
    /// many parts follow.
    Row(Vec<f32>),
    /// A split into parts one above another, with their shares of the height.
    /// As many parts follow.
    Column(Vec<f32>),
}

/// Returns `node` as it is saved. `index` gives the index of a block.
///
/// Returns `None` if a block has no index, or if the arrangement has an empty
/// cell. An arrangement that the user made has none.
pub fn steps(node: &Node, index: &impl Fn(EntityId) -> Option<usize>) -> Option<Vec<Step>> {
    fn add(
        node: &Node,
        index: &impl Fn(EntityId) -> Option<usize>,
        steps: &mut Vec<Step>,
    ) -> Option<()> {
        match node {
            Node::Block(id) => steps.push(Step::Block(index(*id)?)),
            Node::Gap => return None,
            Node::Split(axis, parts) => {
                let shares = parts.iter().map(|part| part.share).collect();
                steps.push(match axis {
                    Axis::Row => Step::Row(shares),
                    Axis::Column => Step::Column(shares),
                });
                for part in parts {
                    add(&part.node, index, steps)?;
                }
            }
        }
        Some(())
    }
    let mut saved = Vec::new();
    add(node, index, &mut saved)?;
    Some(saved)
}

/// Returns the arrangement that was saved as `steps`. `blocks` are the blocks
/// of the window, by their index.
///
/// Returns `None` if this is not an arrangement of some of these blocks, each
/// of them once.
pub fn arrangement(steps: &[Step], blocks: &[EntityId]) -> Option<Node> {
    /// The first arrangement in `steps`, which are left with the rest.
    fn read(steps: &mut &[Step], blocks: &mut [Option<EntityId>]) -> Option<Node> {
        let (step, rest) = steps.split_first()?;
        *steps = rest;
        let (axis, shares) = match step {
            Step::Block(index) => return Some(Node::Block(blocks.get_mut(*index)?.take()?)),
            Step::Row(shares) => (Axis::Row, shares),
            Step::Column(shares) => (Axis::Column, shares),
        };
        if shares.len() < 2 || !shares.iter().all(|share| share.is_normal() && *share > 0.) {
            return None;
        }
        let parts = shares.iter().map(|&share| {
            let node = read(steps, blocks)?;
            Some(Part { share, node })
        });
        Some(Node::Split(axis, parts.collect::<Option<_>>()?))
    }
    // With two parts or more in each, there are fewer splits than blocks. More
    // steps would go deeper than the stack has room for.
    if steps.len() >= 2 * blocks.len() {
        return None;
    }
    let mut blocks: Vec<Option<EntityId>> = blocks.iter().copied().map(Some).collect();
    let mut steps = steps;
    let node = read(&mut steps, &mut blocks)?;
    steps.is_empty().then_some(node)
}

#[cfg(test)]
#[path = "tests/saved_arrangement.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/saved_arrangement_properties.rs"]
mod properties;
