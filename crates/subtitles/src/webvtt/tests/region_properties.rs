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
    let lines = tc.draw(gs::integers::<u32>());
    let [(ax, x), (ay, y), (vx, x2), (vy, y2)] = [(); 4].map(|()| tc.draw(percent()));
    let mut regions = Regions::default();
    regions.add(&format!("id:{id} lines:0"));
    let mut settings = vec![
        format!("id:{id}"),
        format!("width:{width}"),
        format!("lines:{lines}"),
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
    let (left, across) = region.across();
    assert_eq!(across, wide);
    assert!((left - (x2 - x * wide)).abs() <= f32::EPSILON * 4.0);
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
