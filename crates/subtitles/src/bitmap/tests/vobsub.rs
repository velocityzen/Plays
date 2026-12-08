use super::*;

#[test]
fn an_indexs_header_is_read_as_vsfilter_reads_it() {
    let header = "# VobSub index file, v7 (do not modify this line!)\n\
                  size: 720x480\n\
                  org: 10 , -20\n\
                  palette: 000000, f0f0f0, cccccc, 999999\n\
                  custom colors: ON, tridx: 1000, colors: 000000, ffffff, 808080, 0000ff\n\
                  forced subs: ON\n";
    assert_eq!(
        Index::of(header.as_bytes()),
        Index {
            forced_only: true,
            origin: (10, -20),
            colors: Some([0, 0xFF_FF_FF_FF, 0xFF_80_80_80, 0xFF_00_00_FF]),
        }
    );
    // Said nothing of, or off.
    assert_eq!(Index::of(b"size: 720x480\n"), Index::default());
    let off = "custom colors: OFF, tridx: 0000, colors: 000000, ffffff, 808080, 404040\n\
               forced subs: OFF\norg: 1\n";
    assert_eq!(Index::of(off.as_bytes()), Index::default());
    // Lines ending CRLF, and among others that aren't UTF-8.
    assert!(Index::of(b"\xff\xfe: x\r\n forced subs : ON\r\n").forced_only);
    // Keys in any case; an origin it can't read leaves the one before.
    let shouted =
        Index::of(b"FORCED SUBS: on\nORG: 1, 2\nOrg: 3\nCUSTOM COLORS: 1, COLORS: 1, 2, 3, 4");
    assert!(shouted.forced_only);
    assert_eq!(shouted.origin, (1, 2));
    assert!(shouted.colors.is_some());
}

#[test]
fn custom_colors_and_their_transparency_are_read_by_digit() {
    let colors = |value: &str| Index::of(format!("custom colors: {value}").as_bytes()).colors;
    assert_eq!(
        colors("1, tridx: 0110, colors: 1, 2, 3, 4"),
        Some([0xFF_00_00_01, 0, 0, 0xFF_00_00_04])
    );
    assert_eq!(
        colors("on, TRIDX: 0010, Colors:aabbcc,ddeeff, 112233 ,445566ff"),
        Some([0xFF_AA_BB_CC, 0xFF_DD_EE_FF, 0, 0xFF_55_66_FF])
    );
    // Digits other than 1 leave it opaque; without tridx, all are.
    assert_eq!(
        colors("ON, tridx: 2000, colors: 0, 0, 0, 0"),
        Some([0xFF_00_00_00; 4])
    );
    assert_eq!(colors("ON, colors: 0, 0, 0, 0"), Some([0xFF_00_00_00; 4]));
    // Colors past eight digits are black.
    assert_eq!(
        colors("ON, colors: 123456789, 0, 0, 0").map(|colors| colors[0]),
        Some(0xFF_00_00_00)
    );
    // Four colors, or none.
    assert_eq!(colors("ON, tridx: 0000, colors: 0, 0, 0"), None);
    assert_eq!(colors("ON, tridx: 0000"), None);
}

#[test]
fn a_subpicture_shows_in_the_colors_and_place_its_index_gives() {
    let own = [1, 2, 3, 4];
    let plain = Index::default();
    assert!(plain.shows(false) && plain.shows(true));
    assert_eq!(plain.palette(&own), own);
    assert_eq!(plain.place((5, 6)), (5, 6));
    let index = Index {
        forced_only: true,
        origin: (10, -20),
        colors: Some([9, 8, 7, 6]),
    };
    assert!(!index.shows(false) && index.shows(true));
    assert_eq!(index.palette(&own), [9, 8, 7, 6]);
    assert_eq!(index.place((5, 6)), (15, -14));
    assert_eq!(index.place((i32::MAX, i32::MIN)), (i32::MAX, i32::MIN));
}

#[test]
fn a_title_sets_vob_finds_its_ifo_or_its_backup() {
    let folder = std::env::temp_dir().join("subtitles-tests/ifo-beside");
    std::fs::create_dir_all(&folder).unwrap();
    // And beside names that aren't a title set's VOB, as if they were.
    let others = ["XTS_01_0.IFO", "VTS_0A_0.IFO", "VTS_01-0.IFO"];
    for name in ["VTS_01_0.IFO", "vts_02_0.bup", "VIDEO_TS.IFO"]
        .into_iter()
        .chain(others)
    {
        std::fs::write(folder.join(name), "DVDVIDEO-VTS").unwrap();
    }
    let ifo = |name: &str| ifo_beside(&folder.join(name));
    assert_eq!(ifo("VTS_01_1.VOB"), Some(folder.join("VTS_01_0.IFO")));
    assert_eq!(ifo("VTS_01_9.VOB"), Some(folder.join("VTS_01_0.IFO")));
    assert_eq!(ifo("vts_02_1.vob"), Some(folder.join("vts_02_0.bup")));
    // None of its own, or not a title set's.
    assert_eq!(ifo("VTS_03_1.VOB"), None);
    assert_eq!(ifo("VIDEO_TS.VOB"), None);
    assert_eq!(ifo("VTS_01_1.MKV"), None);
    assert_eq!(ifo("VTS_0A_1.VOB"), None);
    assert_eq!(ifo("VTS_01-1.VOB"), None);
    assert_eq!(ifo("VTS_01_X.VOB"), None);
    assert_eq!(ifo("XTS_01_1.VOB"), None);
    assert_eq!(ifo("VTS_01_11.VOB"), None);
}

#[test]
fn a_name_with_a_letter_beyond_ascii_where_a_title_sets_parts_end_is_none() {
    // As many bytes long as a title set's VOB's name, its fourth and fifth
    // one letter.
    let folder = std::env::temp_dir().join("subtitles-tests/ifo-beside");
    for name in ["Café 01.mp4", "Ñoño 1.mkv", "VTSé01_1.VO"] {
        assert_eq!(name.len(), 12);
        assert_eq!(ifo_beside(&folder.join(name)), None, "{name}");
    }
}
