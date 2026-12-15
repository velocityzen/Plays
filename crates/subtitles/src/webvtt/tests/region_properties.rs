use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// A percentage, as WebVTT writes one, and the share it is.
#[hegel::composite]
fn percent(tc: &TestCase) -> (String, f32) {
    let hundredths = tc.draw(gs::integers::<u16>().max_value(10_000));
    let written = format!("{}.{:02}%", hundredths / 100, hundredths % 100);
    let share = written.trim_end_matches('%').parse::<f32>().unwrap() / 100.0;
    (written, share)
}

#[hegel::test]
fn a_regions_settings_read_back_as_written_the_last_of_an_id_kept(tc: TestCase) {
    let id = tc.draw(gs::from_regex(r"[A-Za-z0-9_\-]{1,8}").fullmatch(true));
    let (width, wide) = tc.draw(percent());
    // Any number of rows, as many as a u32 holds at most.
    let written_lines = tc.draw(gs::from_regex(r"[0-9]{1,12}").fullmatch(true));
    let lines = written_lines.parse::<u32>().unwrap_or(u32::MAX);
    let [(ax, x), (ay, y), (vx, x2), (vy, y2)] = [(); 4].map(|()| tc.draw(percent()));
    let mut regions = Regions::default();
    regions.add(&format!("id:{id} lines:0"));
    let mut settings = vec![
        format!("id:{id}"),
        format!("width:{width}"),
        format!("lines:{written_lines}"),
        format!("regionanchor:{ax},{ay}"),
        format!("viewportanchor:{vx},{vy}"),
        "scroll:up".to_owned(),
    ];
    let order: Vec<usize> = tc.draw(gs::permutations((0..settings.len()).collect::<Vec<_>>()));
    settings = order.into_iter().map(|at| settings[at].clone()).collect();
    regions.add(&settings.join(tc.draw(gs::sampled_from(vec![" ", "\n", "\t "]))));
    let region = Region {
        width: wide,
        lines,
        anchor: (x, y),
        viewport: (x2, y2),
    };
    assert_eq!(regions.named(&id), Some(region));
}

/// A region is as wide as it says and as tall as its rows, its anchor's
/// point of it where its viewport anchor is.
#[hegel::test]
fn a_region_is_where_its_anchor_puts_it(tc: TestCase) {
    let share = || tc.draw(percent()).1;
    let region = Region {
        width: share(),
        lines: tc.draw(gs::integers::<u32>().max_value(1000)),
        anchor: (share(), share()),
        viewport: (share(), share()),
    };
    let row = tc.draw(gs::floats::<f32>().min_value(0.0).max_value(1.0));
    let height = region.lines as f32 * row;
    assert_eq!(
        region.across(),
        (
            region.viewport.0 - region.anchor.0 * region.width,
            region.width
        )
    );
    assert_eq!(
        region.down(row),
        (region.viewport.1 - region.anchor.1 * height, height)
    );
}

#[hegel::test]
fn any_settings_are_a_region_its_values_in_range_or_none(tc: TestCase) {
    let settings = tc.draw(gs::text().max_size(60));
    let mut regions = Regions::default();
    regions.add(&settings);
    let id = settings
        .split_ascii_whitespace()
        .filter_map(|setting| setting.strip_prefix("id:"))
        .next_back()
        .filter(|id| !id.is_empty());
    let region = id.and_then(|id| regions.named(id));
    assert_eq!(region.is_some(), id.is_some());
    if let Some(region) = region {
        for share in [region.width, region.anchor.0, region.anchor.1] {
            assert!((0.0..=1.0).contains(&share));
        }
        assert!((0.0..=1.0).contains(&region.viewport.0));
        assert!((0.0..=1.0).contains(&region.viewport.1));
    }
}
