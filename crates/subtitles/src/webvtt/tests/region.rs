use super::*;

/// The region a REGION block of `settings` gives `id`.
fn region(settings: &str) -> Option<Region> {
    let mut regions = Regions::default();
    regions.add(settings);
    regions.named("a")
}

#[test]
fn a_regions_settings_are_read_as_the_spec_reads_them() {
    assert_eq!(
        region("id:a"),
        Some(Region {
            width: 1.0,
            lines: 3,
            anchor: (0.0, 1.0),
            viewport: (0.0, 1.0),
        })
    );
    assert_eq!(
        region("id:a width:40%\nlines:5\tregionanchor:10%,20% viewportanchor:30%,40.5% scroll:up"),
        Some(Region {
            width: 0.4,
            lines: 5,
            anchor: (0.1, 0.2),
            viewport: (0.3, 0.405),
        })
    );
    // As many rows as there may be.
    assert_eq!(region("id:a lines:0").unwrap().lines, 0);
    assert_eq!(region("id:a lines:99999999999").unwrap().lines, u32::MAX);
    // Those that don't read passed over, the last that does kept.
    for settings in [
        "id:a width:40",
        "id:a width:101%",
        "id:a lines:",
        "id:a lines:-1",
        "id:a lines:1.5",
        "id:a regionanchor:10%",
        "id:a regionanchor:10%,x%",
        "id:a viewportanchor:x%,10%",
        "id:a viewportanchor:,",
        "id:a lines 2",
    ] {
        assert_eq!(region(settings), Some(Region::default()), "{settings:?}");
    }
    assert_eq!(region("id:a lines:1 lines:2").unwrap().lines, 2);
    assert_eq!(region("id:b id:a"), Some(Region::default()));
}

#[test]
fn a_region_is_named_by_the_last_of_its_identifier_and_kept_only_with_one() {
    let mut regions = Regions::default();
    for settings in [
        "id:a lines:1",
        "id:b lines:2",
        "id:a lines:4",
        "lines:5",
        "id: lines:6",
    ] {
        regions.add(settings);
    }
    let lines = ["a", "b", "c", ""].map(|id| regions.named(id).map(|region| region.lines));
    assert_eq!(lines, [Some(4), Some(2), None, None]);
    assert_eq!(regions.0.len(), 3);
}

#[test]
fn a_region_is_where_its_anchor_is_on_the_picture() {
    let region = Region {
        width: 0.4,
        lines: 2,
        anchor: (0.5, 1.0),
        viewport: (0.5, 0.9),
    };
    let near =
        |(a, b): (f32, f32), (c, d): (f32, f32)| (a - c).abs() < 1e-6 && (b - d).abs() < 1e-6;
    assert!(near(region.across(), (0.3, 0.4)), "{:?}", region.across());
    assert!(
        near(region.down(0.06), (0.78, 0.12)),
        "{:?}",
        region.down(0.06)
    );
    let top_left = Region {
        anchor: (0.0, 0.0),
        viewport: (0.25, 0.1),
        ..region
    };
    assert!(near(top_left.across(), (0.25, 0.4)));
    assert!(near(top_left.down(0.1), (0.1, 0.2)));
}
