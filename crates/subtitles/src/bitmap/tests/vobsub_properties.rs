use hegel::TestCase;
use hegel::generators as gs;

use super::*;

#[hegel::test]
fn an_indexs_header_reads_back_as_written(tc: TestCase) {
    let forced = tc.draw(gs::booleans());
    let origin = (
        tc.draw(gs::integers::<i32>()),
        tc.draw(gs::integers::<i32>()),
    );
    let custom = tc.draw(gs::optional(hegel::tuples!(
        gs::arrays::<_, bool, 4>(gs::booleans()),
        gs::arrays::<_, u32, 4>(gs::integers::<u32>().max_value(0xFF_FFFF))
    )));
    let newline = tc.draw(gs::sampled_from(vec!["\n", "\r\n"]));
    let mut header = vec![
        "# VobSub index file, v7".to_owned(),
        "size: 720x480".to_owned(),
        format!("org: {}, {}", origin.0, origin.1),
        format!("forced subs: {}", if forced { "ON" } else { "OFF" }),
    ];
    if let Some((clear, rgb)) = custom {
        let tridx: String = clear
            .iter()
            .map(|clear| if *clear { '1' } else { '0' })
            .collect();
        let colors: Vec<String> = rgb.iter().map(|rgb| format!("{rgb:06x}")).collect();
        header.push(format!(
            "custom colors: ON, tridx: {tridx}, colors: {}",
            colors.join(", ")
        ));
    }
    let index = Index::of(header.join(newline).as_bytes());
    let colors = custom.map(|(clear, rgb)| {
        let mut colors = [0; 4];
        for at in 0..4 {
            colors[at] = if clear[at] {
                0
            } else {
                0xFF_00_00_00 | rgb[at]
            };
        }
        colors
    });
    assert_eq!(
        index,
        Index {
            forced_only: forced,
            origin,
            colors
        }
    );
    assert_eq!(index.shows(false), !forced);
    assert!(index.shows(true));
}

#[hegel::test]
fn any_header_moves_subpictures_without_overflowing(tc: TestCase) {
    let header = tc.draw(gs::binary().max_size(80));
    let index = Index::of(&header);
    let at = (
        tc.draw(gs::integers::<i32>()),
        tc.draw(gs::integers::<i32>()),
    );
    let (x, y) = index.place(at);
    assert_eq!(
        i64::from(x),
        (i64::from(at.0) + i64::from(index.origin.0)).clamp(i32::MIN.into(), i32::MAX.into())
    );
    assert_eq!(
        i64::from(y),
        (i64::from(at.1) + i64::from(index.origin.1)).clamp(i32::MIN.into(), i32::MAX.into())
    );
    let own = [1, 2, 3, 4];
    assert_eq!(index.palette(&own).len(), 4);
}
