use super::*;

#[test]
fn outlines_ring_their_letters_more_densely_the_wider_they_are() {
    let radii = |width: f32| {
        let mut radii: Vec<(u32, usize)> = Vec::new();
        for (x, y) in ring([width; 2]) {
            let radius = (x.hypot(y) * 100.0).round() as u32;
            match radii.last_mut() {
                Some((last, count)) if *last == radius => *count += 1,
                _ => radii.push((radius, 1)),
            }
        }
        radii
    };
    assert!(ring([0.0; 2]).is_empty());
    assert_eq!(radii(1.5), [(150, 8)], "a thin one, 8 around");
    assert_eq!(radii(2.5), [(250, 16)], "past 2, 16");
    assert_eq!(radii(6.0), [(300, 16), (600, 16)], "a ring each 3 out");
    assert_eq!(
        radii(30.0),
        [(1000, 16), (2000, 16), (3000, 16)],
        "3 at most"
    );
}
