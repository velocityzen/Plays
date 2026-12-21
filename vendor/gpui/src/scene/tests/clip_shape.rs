//! Plays: the shapes a scene keeps to clip to, their edges and the bands
//! of rows each crosses, and how they're added again when a scene is
//! replayed.

use super::*;

fn at(x: f32, y: f32) -> Point<ScaledPixels> {
    point(ScaledPixels(x), ScaledPixels(y))
}

fn edge(from: Point<ScaledPixels>, to: Point<ScaledPixels>) -> ClipEdge {
    ClipEdge { from, to }
}

/// A shape's level edges are left out, as they cover nothing, and its
/// bounds are around the rest. It's numbered from 1, after those before
/// it, keeps whether it's inverse and the one it's within, and its edges
/// follow theirs.
#[test]
fn a_shapes_level_edges_are_left_out_and_its_bounds_are_around_the_rest() {
    let mut scene = Scene::default();
    let outer = scene.push_clip_shape(
        [
            [at(0., 0.), at(10., 0.)],
            [at(10., 0.), at(10., 8.)],
            [at(10., 8.), at(2., 8.)],
            [at(2., 8.), at(0., 0.)],
        ],
        true,
        0,
    );
    let inner = scene.push_clip_shape([[at(1., 1.), at(1., 3.)]], false, outer);
    assert_eq!((outer, inner), (1, 2));
    assert_eq!(
        scene.clip_edges,
        [
            edge(at(10., 0.), at(10., 8.)),
            edge(at(2., 8.), at(0., 0.)),
            edge(at(1., 1.), at(1., 3.)),
        ]
    );
    assert_eq!(
        scene.clip_shapes,
        [
            ClipShape {
                bounds: Bounds::from_corners(at(0., 0.), at(10., 8.)),
                start: 0,
                count: 2,
                inverse: 1,
                outer: 0,
                bands: 0,
                rows: 4,
            },
            ClipShape {
                bounds: Bounds::from_corners(at(1., 1.), at(1., 3.)),
                start: 2,
                count: 1,
                inverse: 0,
                outer: 1,
                bands: 7,
                rows: 4,
            },
        ]
    );
}

/// A shape of level edges alone has none, and covers nothing: no bounds
/// and no bands.
#[test]
fn a_shape_of_level_edges_alone_has_none_and_no_bands() {
    let mut scene = Scene::default();
    let shape = scene.push_clip_shape([[at(0., 5.), at(9., 5.)]], false, 0);
    assert_eq!(shape, 1);
    assert!(scene.clip_edges.is_empty());
    let ClipShape {
        bounds,
        count,
        bands,
        ..
    } = scene.clip_shapes[0];
    assert_eq!((bounds, count), (Bounds::default(), 0));
    assert_eq!(scene.clip_bands[bands as usize..], [bands + 1]);
}

/// Each band of four rows, from the top of the row a shape starts in,
/// lists the edges that cross it, some of it: where each band's edges
/// start, where the last's end, then each band's edges, by where they are
/// among all the scene's edges.
#[test]
fn each_band_of_rows_lists_the_edges_that_cross_it() {
    let mut scene = Scene::default();
    scene.push_clip_shape([[at(0., 0.), at(0., 12.)]], false, 0);
    let before = scene.clip_bands.len() as u32;
    let shape = scene.push_clip_shape(
        [
            // Down all three bands.
            [at(0., 0.), at(0., 12.)],
            // Up the lower two.
            [at(5., 12.), at(5., 4.)],
            // Up the top one.
            [at(5., 4.), at(10., 0.)],
        ],
        false,
        0,
    );
    let bands = scene.clip_shapes[shape as usize - 1].bands;
    assert_eq!(bands, before);
    let b = before;
    assert_eq!(
        scene.clip_bands[b as usize..],
        [b + 4, b + 6, b + 8, b + 10, 1, 3, 1, 2, 1, 2]
    );

    // Rows start at the top of the row its top is in: an edge from just
    // past row 5 is in the second band of a shape from row 1.
    let mut scene = Scene::default();
    scene.push_clip_shape(
        [[at(0., 1.9), at(0., 9.)], [at(3., 5.2), at(3., 6.)]],
        false,
        0,
    );
    assert_eq!(scene.clip_bands, [3, 4, 6, 0, 0, 1]);
}

/// A replayed shape is added again once, after the one it's within, as
/// it was, and numbered as the new scene numbers it; one it's not within
/// isn't added.
#[test]
fn a_replayed_shape_is_added_again_once_after_the_one_its_within() {
    let mut painted = Scene::default();
    let outer = painted.push_clip_shape([[at(0., 0.), at(0., 8.)]], false, 0);
    let inner = painted.push_clip_shape([[at(2., 8.), at(1., 2.)]], true, outer);
    painted.push_clip_shape([[at(7., 0.), at(7., 1.)]], false, 0);
    let mut scene = Scene::default();
    scene.push_clip_shape([[at(9., 9.), at(9., 3.)]], false, 0);
    let mut shapes = vec![0; painted.clip_shapes.len()];
    assert_eq!(scene.replay_clip_shape(inner, &painted, &mut shapes), 3);
    assert_eq!(scene.replay_clip_shape(inner, &painted, &mut shapes), 3);
    assert_eq!(scene.replay_clip_shape(outer, &painted, &mut shapes), 2);
    assert_eq!(scene.replay_clip_shape(0, &painted, &mut shapes), 0);
    assert_eq!(shapes, [2, 3, 0]);
    let [_, replayed_outer, replayed_inner] = scene.clip_shapes[..] else {
        panic!("three shapes: {:?}", scene.clip_shapes);
    };
    assert_eq!((replayed_outer.inverse, replayed_outer.outer), (0, 0));
    assert_eq!((replayed_inner.inverse, replayed_inner.outer), (1, 2));
    let edges = |shape: ClipShape| {
        scene.clip_edges[shape.start as usize..][..shape.count as usize].to_vec()
    };
    assert_eq!(edges(replayed_outer), [edge(at(0., 0.), at(0., 8.))]);
    assert_eq!(edges(replayed_inner), [edge(at(2., 8.), at(1., 2.))]);
}
