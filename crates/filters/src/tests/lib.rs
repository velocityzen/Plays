#[path = "reference.rs"]
pub(crate) mod reference;

use super::*;

#[test]
fn does_nothing_till_asked() {
    assert!(!Filters::default().any());
    let deinterlace = Filters {
        deinterlace: true,
        ..Filters::default()
    };
    assert!(deinterlace.any());
    for deblock in [Deblock::Light, Deblock::Strong] {
        let filters = Filters {
            deblock,
            ..Filters::default()
        };
        assert!(filters.any(), "{deblock:?}");
    }
}

#[test]
fn smooths_edges_at_h264s_levels_scaled_to_their_bits() {
    assert_eq!(Edges::of(Deblock::Off, 8, false), None);
    let light = Edges::of(Deblock::Light, 8, false).unwrap();
    assert_eq!(
        light,
        Edges {
            alpha: 50,
            beta: 11,
            tc0: 2,
            strong: 0,
            chroma: 0,
            most: 255,
        }
    );
    let strong = Edges::of(Deblock::Strong, 8, true).unwrap();
    assert_eq!(
        strong,
        Edges {
            alpha: 101,
            beta: 14,
            tc0: 3,
            strong: 1,
            chroma: 1,
            most: 255,
        }
    );
    let ten = Edges::of(Deblock::Light, 10, false).unwrap();
    assert_eq!((ten.alpha, ten.beta, ten.tc0, ten.most), (200, 44, 8, 1023));
    let sixteen = Edges::of(Deblock::Strong, 16, false).unwrap();
    assert_eq!((sixteen.alpha, sixteen.most), (101 << 8, 65535));
}
