use hegel::TestCase;
use hegel::generators::{self as gs, Generator};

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
fn any_header_is_read_to_an_index(tc: TestCase) {
    let header = tc.draw(gs::binary().max_size(80));
    let index = Index::of(&header);
    // A subpicture's own colors, unless it has its own.
    let own = [1, 2, 3, 4];
    match &index.colors {
        None => assert_eq!(index.palette(&own), own),
        Some(colors) => assert_eq!(index.palette(&own), colors.as_slice()),
    }
}

/// Wherever a subpicture is and any origin moves it, it's moved by it, as
/// far as an `i32` goes.
#[hegel::test]
fn any_origin_moves_subpictures_without_overflowing(tc: TestCase) {
    let index = Index {
        origin: (
            tc.draw(gs::integers::<i32>()),
            tc.draw(gs::integers::<i32>()),
        ),
        ..Index::default()
    };
    let at = (
        tc.draw(gs::integers::<i32>()),
        tc.draw(gs::integers::<i32>()),
    );
    let (x, y) = index.place(at);
    let moved =
        |at: i32, by: i32| (i64::from(at) + i64::from(by)).clamp(i32::MIN.into(), i32::MAX.into());
    assert_eq!(i64::from(x), moved(at.0, index.origin.0));
    assert_eq!(i64::from(y), moved(at.1, index.origin.1));
}

/// A file's name: as many bytes long as a title set's VOB's, with a
/// letter of any script among its first five characters, or of pieces of
/// a title set's VOB's name and such letters, of any length.
#[hegel::composite]
fn file_name(tc: &TestCase) -> String {
    let name = if tc.draw(gs::booleans()) {
        let head = tc.draw(gs::from_regex("[ -.0-~]{0,4}"));
        let letter = tc.draw(gs::characters());
        let tail = tc.draw(gs::from_regex("[ -.0-~]{12}"));
        let mut name = format!("{head}{letter}");
        let room = 12usize.saturating_sub(name.len());
        name.extend(tail.chars().take(room));
        name
    } else {
        let piece = hegel::one_of!(
            gs::characters().map(String::from),
            gs::sampled_from(vec!["VTS_", "vts_", "01", "_", "1", ".VOB", ".vob"])
                .map(str::to_owned),
        );
        tc.draw(gs::vecs(piece).max_size(8)).concat()
    };
    tc.assume(!name.contains('/'));
    name
}

#[hegel::test]
fn any_file_name_finds_an_ifo_only_as_a_title_sets_vob(tc: TestCase) {
    let name = tc.draw(file_name());
    let folder = std::env::temp_dir().join("subtitles-tests/ifo-beside-any");
    std::fs::create_dir_all(&folder).unwrap();
    for ifo in ["VTS_01_0.IFO", "vts_01_0.bup"] {
        std::fs::write(folder.join(ifo), "DVDVIDEO-VTS").unwrap();
    }
    if let Some(ifo) = ifo_beside(&folder.join(&name)) {
        assert!(name.len() == 12 && name.is_ascii(), "{name:?}");
        let ifo = ifo.file_name().unwrap().to_str().unwrap();
        assert!(
            ifo[..7].eq_ignore_ascii_case(&name[..7]),
            "{ifo} for {name}"
        );
    }
}
