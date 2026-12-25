use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::player_window::arrangement::Side;

const GAP: f32 = 2.;
const NONE: Size<Pixels> = size(px(0.), px(0.));
const SCREEN: Size<Pixels> = size(px(1920.), px(1080.));

fn ids<const N: usize>() -> [EntityId; N] {
    std::array::from_fn(|at| EntityId::from(at as u64 + 1))
}

/// Where each block of `node` is in a window `room` big, with the gaps
/// between them, as the grid draws them, and how big that is.
fn drawn(node: &Node, room: (f32, f32), cells: &mut Vec<(EntityId, (f32, f32))>) {
    let (axis, parts) = match node {
        Node::Block(id) => return cells.push((*id, room)),
        Node::Gap => return,
        Node::Split(axis, parts) => (axis, parts),
    };
    let total: f32 = parts.iter().map(|part| part.share).sum();
    let gaps = GAP * (parts.len() - 1) as f32;
    for part in parts {
        let share = part.share / total;
        let room = match axis {
            Axis::Row => ((room.0 - gaps) * share, room.1),
            Axis::Column => (room.0, (room.1 - gaps) * share),
        };
        drawn(&part.node, room, cells);
    }
}

#[test]
fn a_block_alone_has_its_pictures_shape() {
    let [a] = ids();
    let shape = Shape::of(&Node::Block(a), &|_| 1.5).unwrap();
    assert_eq!(
        shape.covering(600. * 400., NONE, SCREEN),
        Some(size(px(600.), px(400.)))
    );
    assert_eq!(Shape::of(&Node::Gap, &|_| 1.5), None);
}

#[test]
fn a_rows_cells_are_as_tall_and_a_columns_as_wide_as_each_other() {
    let [a, b] = ids();
    // One wide, one tall.
    let ratio = |id| if id == a { 2. } else { 0.5 };
    let row = Node::grid(&[a, b], 2).unwrap();
    let shape = Shape::of(&row, &ratio).unwrap();
    assert!(shape.has(size(px(200. + GAP + 50.), px(100.))));
    let column = Node::grid(&[a, b], 1).unwrap();
    let shape = Shape::of(&column, &ratio).unwrap();
    assert!(shape.has(size(px(100.), px(50. + GAP + 200.))));
    assert!(!shape.has(size(px(100.), px(260.))));
}

#[test]
fn room_left_in_a_row_is_as_wide_as_a_cell_there() {
    let [a, b, c] = ids();
    let grid = Node::grid(&[a, b, c], 2).unwrap();
    let shape = Shape::of(&grid, &|_| 2.).unwrap();
    // Two rows of two, one cell of them empty.
    let whole = size(px(400. + GAP), px(200. + GAP));
    assert!(shape.has(whole));
    let mut cells = Vec::new();
    drawn(
        &fitted(grid, &|_| 2., whole),
        (400. + GAP, 200. + GAP),
        &mut cells,
    );
    assert_eq!(cells.len(), 3);
    for (id, (width, height)) in cells {
        assert!((width - 200.).abs() < 0.1, "{id:?}: {width}");
        assert!((height - 100.).abs() < 0.1, "{id:?}: {height}");
    }
}

#[test]
fn a_size_is_no_smaller_than_it_can_be_nor_bigger_than_the_screen() {
    let [a] = ids();
    let node = Node::Block(a);
    let tall = Shape::of(&node, &|_| 0.5).unwrap();
    let least = size(px(480.), px(320.));
    assert_eq!(
        tall.covering(0., least, SCREEN),
        Some(size(px(480.), px(960.)))
    );
    assert_eq!(
        tall.covering(1e9, least, SCREEN),
        Some(size(px(540.), px(1080.)))
    );
    // So wide that at its least height it's wider than the screen: no size
    // will do.
    let ribbon = Shape::of(&node, &|_| 10.).unwrap();
    assert_eq!(ribbon.covering(1e6, least, SCREEN), None);
}

#[test]
fn at_its_own_size_no_block_shows_smaller_than_its_picture() {
    let [a, b] = ids();
    let (big, small) = (size(px(1280.), px(720.)), size(px(320.), px(240.)));
    let own = |id| Some(if id == a { big } else { small });
    let ratio = |id| {
        let own: Size<Pixels> = own(id).unwrap();
        own.width / own.height
    };
    let sized = |node: &Node, own: &dyn Fn(EntityId) -> Option<Size<Pixels>>, most| {
        let shape = Shape::of(node, &ratio).unwrap();
        shape.at_own_size(node, &ratio, &|id| own(id), NONE, most)
    };
    // Side by side, the small one is as tall as the big one; one over the
    // other, as wide.
    let row = Node::grid(&[a, b], 2).unwrap();
    let wide = size(px(4000.), px(4000.));
    assert_eq!(
        sized(&row, &own, wide),
        Some(size(px(1280. + GAP + 960.), px(720.)))
    );
    let column = Node::grid(&[a, b], 1).unwrap();
    assert_eq!(
        sized(&column, &own, wide),
        Some(size(px(1280.), px(720. + GAP + 960.)))
    );
    // Too big for the screen, both are scaled down; and one not known yet
    // asks for nothing.
    let fits = sized(&row, &own, SCREEN).unwrap();
    assert_eq!(fits.width, SCREEN.width);
    let known = |id| (id == b).then_some(small);
    assert_eq!(
        sized(&row, &known, wide),
        Some(size(px((1280_f32 / 3.).round() + GAP + 320.), px(240.)))
    );
}

/// Blocks with pictures of any shapes, in a grid or moved about by hand: at
/// any size a window locked to them takes, every cell is as its picture is,
/// but for the window being sized in whole pixels; and as a user drags its
/// width, the height it holds is the one that goes with it.
#[hegel::test(test_cases = 200)]
fn every_cell_is_as_its_picture_is_however_theyre_arranged(tc: TestCase) {
    let count = tc.draw(gs::integers::<u64>().min_value(1).max_value(7));
    let ids: Vec<EntityId> = (1..=count).map(EntityId::from).collect();
    let ratios: Vec<f32> = (ids.iter())
        .map(|_| {
            let percent = tc.draw(gs::integers::<u16>().min_value(40).max_value(280));
            f32::from(percent) / 100.
        })
        .collect();
    let ratio = |id: EntityId| ratios[ids.iter().position(|&other| other == id).unwrap()];
    let columns = tc.draw(gs::integers::<usize>().min_value(1).max_value(4));
    let mut node = Node::grid(&ids, columns).unwrap();
    let pick = |tc: &TestCase, of: usize| tc.draw(gs::integers::<usize>().max_value(of - 1));
    let sides = [Side::Left, Side::Right, Side::Above, Side::Below];
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(12)) {
        let (id, beside) = (ids[pick(&tc, ids.len())], ids[pick(&tc, ids.len())]);
        if id != beside {
            let side = sides[pick(&tc, sides.len())];
            node = node.without_gaps().unwrap();
            node = node.without(id).unwrap().with(id, beside, side);
        }
    }

    let shape = Shape::of(&node, &ratio).unwrap();
    let area = tc.draw(
        gs::integers::<u32>()
            .min_value(200_000)
            .max_value(8_000_000),
    ) as f32;
    let endless = size(px(1e6), px(1e6));
    let window = shape.covering(area, NONE, endless).unwrap();
    assert!(shape.has(window), "{window:?}");
    let covered = f32::from(window.width) * f32::from(window.height);
    assert!((covered - area).abs() < area * 0.01, "{covered} of {area}");

    let laid_out = fitted(node.clone(), &ratio, window);
    let room = (f32::from(window.width), f32::from(window.height));
    let mut cells = Vec::new();
    drawn(&laid_out, room, &mut cells);
    let mut found: Vec<EntityId> = cells.iter().map(|&(id, _)| id).collect();
    found.sort();
    assert_eq!(found, ids, "each once: {laid_out:?}");
    for (id, (width, height)) in cells {
        // Off by no more than the window is, rounded.
        let across = (width - height * ratio(id)).abs();
        let down = (height - width / ratio(id)).abs();
        assert!(across.min(down) < 1., "{id:?}: {width} by {height}");
    }

    let toolbar = px(44.);
    let held = shape.held(toolbar, NONE);
    let height = held.height_at(window.width) - toolbar;
    assert!(shape.has(size(window.width, height)), "{height:?}");
    assert!((held.width_at(height + toolbar) - window.width).abs() < px(0.1));
    assert!(held.base.width >= px(0.) && held.base.height >= toolbar);
}

/// A room of another shape, as in full screen, is taken up whole, each cell
/// as near its picture's shape as that lets it.
#[test]
fn a_room_of_another_shape_is_shared_as_its_own_is() {
    let [a, b] = ids();
    let ratio = |id| if id == a { 2. } else { 0.5 };
    let row = Node::grid(&[a, b], 2).unwrap();
    for room in [SCREEN, size(px(500.), px(3000.))] {
        let cells = fitted(row.clone(), &ratio, room).cells(room);
        let [first, second] = [cells[0].1.size, cells[1].1.size];
        assert_eq!(first.height, room.height);
        assert!((first.width + second.width - room.width).abs() < px(0.1));
        assert!(((first.width / second.width) - 4.).abs() < 0.01, "{room:?}");
    }
}
