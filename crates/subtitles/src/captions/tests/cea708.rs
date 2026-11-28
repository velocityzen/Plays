use super::*;

/// The `cc_data` triplets of a DTVCC packet of `blocks`, each a service
/// and its bytes, an extended service's number first.
fn packet(blocks: &[(u8, &[u8])]) -> Vec<[u8; 3]> {
    let mut data = vec![0];
    for &(service, bytes) in blocks {
        let size = bytes.len() - usize::from(service == 7);
        assert!(size < 32, "a block of {size} bytes");
        data.push(service << 5 | u8::try_from(size).unwrap());
        data.extend(bytes);
    }
    if data.len() % 2 == 1 {
        data.push(0);
    }
    data[0] = u8::try_from(data.len() / 2).unwrap();
    data.chunks(2)
        .enumerate()
        .map(|(at, pair)| [if at == 0 { 0xFF } else { 0xFE }, pair[0], pair[1]])
        .collect()
}

/// `captions` with service 1's `bytes` read; whether what shows changed.
fn read(captions: &mut Cea708, bytes: &[u8]) -> bool {
    let mut changed = false;
    for triplet in packet(&[(1, bytes)]) {
        changed |= captions.push(triplet);
    }
    changed
}

/// What `captions` shows: each window's words.
fn words(captions: &Cea708) -> Vec<String> {
    let mut texts = Vec::new();
    captions.shown(&mut texts);
    texts.into_iter().map(|text| text.text).collect()
}

/// Window 0 defined, shown or not, `rows` × `columns`, its bottom middle
/// at the grid's, in window style `style` and pen style 1.
fn define(visible: bool, (rows, columns): (u8, u8), style: u8) -> [u8; 7] {
    let visible = if visible { 0x20 } else { 0 };
    [
        0x98,
        visible,
        74,
        105,
        0x70 | (rows - 1),
        columns - 1,
        style << 3 | 1,
    ]
}

/// What a window of `define` shows once `bytes` are written to it.
fn written(define: [u8; 7], bytes: &[u8]) -> Vec<String> {
    let mut captions = Cea708::new(true);
    for triplet in packet(&[(1, &define), (1, bytes)]) {
        captions.push(triplet);
    }
    words(&captions)
}

/// Window 0, one row of 32 shown, its bottom middle at the grid's.
const SHOWN: [u8; 7] = [0x98, 0x20, 74, 105, 0x70, 31, 0x09];

#[test]
fn a_shown_windows_rows_show_where_its_anchored() {
    let mut captions = Cea708::new(true);
    // Defined shown, two rows of 32, its bottom middle at the grid's.
    let two = define(true, (2, 32), 1);
    assert!(read(&mut captions, &[&two[..], b"Hi\rthere"].concat()));
    let mut texts = Vec::new();
    captions.shown(&mut texts);
    assert_eq!(texts.len(), 1);
    assert_eq!(texts[0].text, "Hi\nthere");
    let cue_box = texts[0].cue_box.unwrap();
    let width = 32.0 / 42.0 * 0.8;
    assert_eq!(
        cue_box.line,
        Some(Line::Share {
            at: 0.1 + 74.0 / 75.0 * 0.8,
            anchor: Anchor::End
        })
    );
    let (left, wide) = cue_box.across.unwrap();
    assert!((left - (0.5 - width / 2.0)).abs() < 1e-6, "{left}");
    assert!((wide - width).abs() < 1e-6, "{wide}");
    assert_eq!(cue_box.align, Align::Left);
    // Hidden, shown and toggled.
    for (command, shown) in [(0x8A, false), (0x89, true), (0x8B, false), (0x8B, true)] {
        read(&mut captions, &[command, 0x01]);
        assert_eq!(words(&captions).len(), usize::from(shown), "{command:x}");
    }
    // Of other windows, none.
    read(&mut captions, &[0x8A, 0xFE]);
    assert_eq!(words(&captions), ["Hi\nthere"]);
    // Defined hidden, nothing shows; nor a window of spaces.
    assert_eq!(written(define(false, (1, 32), 1), b"Hi"), [""; 0]);
    assert_eq!(written(define(true, (1, 32), 1), b"   "), [""; 0]);
}

#[test]
fn a_windows_anchor_is_on_the_grid_of_its_picture_or_a_share_of_the_way() {
    let placed = |wide: bool, define: [u8; 7]| {
        let mut captions = Cea708::new(wide);
        read(&mut captions, &[&define[..], b"x"].concat());
        let mut texts = Vec::new();
        captions.shown(&mut texts);
        texts[0].cue_box.unwrap()
    };
    // Its top left 80 of 4:3's 160 across, 0 down.
    let top_left = placed(false, [0x98, 0x20, 0, 80, 0x00, 15, 0x09]);
    assert_eq!(
        top_left.line,
        Some(Line::Share {
            at: 0.1,
            anchor: Anchor::Start
        })
    );
    let (left, width) = top_left.across.unwrap();
    assert!((left - 0.5).abs() < 1e-6 && (width - 0.4).abs() < 1e-6);
    // Its right middle half way across and down.
    let middle = placed(true, [0x98, 0x20, 0x80 | 50, 50, 0x50, 20, 0x09]);
    assert_eq!(
        middle.line,
        Some(Line::Share {
            at: 0.5,
            anchor: Anchor::Center
        })
    );
    let (left, width) = middle.across.unwrap();
    assert!((left + width - 0.5).abs() < 1e-6, "{left} {width}");
    // On the picture, however wide or far over it is.
    let over = placed(true, [0x98, 0x20, 0, 209, 0x00, 63, 0x09]);
    let (left, width) = over.across.unwrap();
    assert!((left - 0.2).abs() < 1e-6 && (width - 0.8).abs() < 1e-6);
    let below = placed(true, [0x98, 0x20, 0x80 | 120, 50, 0x00, 15, 0x09]);
    let Some(Line::Share { at, .. }) = below.line else {
        panic!("{below:?}");
    };
    assert!((at - 0.9).abs() < 1e-6, "{at}");
}

#[test]
fn the_pen_writes_moves_and_erases_as_commands_say() {
    let (one, two) = (define(true, (1, 32), 1), define(true, (2, 32), 1));
    // A carriage return past the last row scrolls the rows up.
    assert_eq!(written(two, b"a\rbc\rd"), ["bc\nd"]);
    // Back over a letter, a row erased, the window cleared, the pen at
    // their starts.
    assert_eq!(written(one, b"ab\x08c"), ["ac"]);
    assert_eq!(written(one, b"ab\x08"), ["a"]);
    assert_eq!(written(one, b"a\x08b"), ["b"]);
    assert_eq!(written(two, b"a\rbc\x0Ed"), ["a\nd"]);
    assert_eq!(written(one, b"a\x0Cb"), ["b"]);
    assert_eq!(written(one, b"\x08a"), ["a"]);
    let full = define(true, (1, 2), 1);
    assert_eq!(written(full, b"ab\x0Ecd"), ["cd"]);
    assert_eq!(written(full, b"ab\x0Ccd"), ["cd"]);
    // Rows with nothing in them kept.
    assert_eq!(written(two, b"a"), ["a\n"]);
    // Put somewhere, as far as the window reaches.
    assert_eq!(written(two, &[0x92, 1, 3, b'x']), ["\nx"]);
    assert_eq!(written(two, &[0x92, 9, 99, b'x', b'y']), ["\nx"]);
    // Past the last column, not written, or on the next row where it
    // wraps (window style 4).
    assert_eq!(written(define(true, (1, 2), 1), b"abc"), ["ab"]);
    assert_eq!(written(define(true, (2, 2), 4), b"abc"), ["ab\nc"]);
    // As justified: centred (style 3), or as SWA says.
    let mut captions = Cea708::new(true);
    read(
        &mut captions,
        &[&define(true, (1, 9), 3)[..], b"a"].concat(),
    );
    let mut texts = Vec::new();
    captions.shown(&mut texts);
    assert_eq!(texts[0].align, Align::Center);
    read(&mut captions, &[0x97, 0, 0, 0x01, 0]);
    captions.shown(&mut texts);
    assert_eq!(texts[0].align, Align::Right);
}

#[test]
fn windows_are_written_to_cleared_and_deleted_as_commands_say() {
    let mut captions = Cea708::new(true);
    // Windows 0 and 1, the second written to last.
    let second = [0x99, 0x22, 10, 105, 0x10, 31, 0x09];
    read(&mut captions, &[&SHOWN[..], b"a", &second, b"b"].concat());
    assert_eq!(words(&captions), ["b", "a"]);
    // Back to the first; to one not defined, not.
    read(&mut captions, &[0x80, b'c', 0x87, b'd']);
    assert_eq!(words(&captions), ["b", "acd"]);
    // The second cleared, then deleted, and what's written then lost.
    read(&mut captions, &[0x88, 0x02]);
    assert_eq!(words(&captions), ["acd"]);
    read(&mut captions, &[0x81, b'e', 0x8C, 0x02, b'f']);
    assert_eq!(words(&captions), ["acd"]);
    read(&mut captions, &[0x81, b'g']);
    assert_eq!(words(&captions), ["acd"]);
    // Defined again, it keeps what it has as far as it reaches.
    read(&mut captions, &[0x98, 0x20, 74, 105, 0x70, 1, 0x00]);
    assert_eq!(words(&captions), ["ac"]);
    // All of them reset.
    read(&mut captions, &[0x8F, b'h']);
    assert_eq!(words(&captions), [""; 0]);
}

#[test]
fn the_highest_in_priority_is_shown_last() {
    let mut captions = Cea708::new(true);
    let low = [0x98, 0x23, 74, 105, 0x70, 31, 0x09];
    let high = [0x99, 0x21, 74, 105, 0x70, 31, 0x09];
    read(&mut captions, &[&high[..], b"high", &low, b"low"].concat());
    assert_eq!(words(&captions), ["low", "high"]);
}

#[test]
fn the_pen_styles_the_text_under_file_styles() {
    let mut captions = Cea708::new(true);
    // Italic and underlined, red on translucent blue, then the default.
    let pen = [0x90, 0, 0xC0, 0x91, 0x30, 0x83, 0];
    read(
        &mut captions,
        &[
            &SHOWN[..],
            &pen,
            b"a",
            &[0x90, 0, 0, 0x91, 0x3F, 0x00, 0],
            b"b",
        ]
        .concat(),
    );
    let mut texts = Vec::new();
    captions.shown(&mut texts);
    let looks: Vec<_> = texts[0]
        .spans
        .iter()
        .map(|span| (span.italic, span.underline, span.color, span.background))
        .collect();
    assert_eq!(
        looks,
        [
            (true, true, Some(0xFF_00_00), Some(0x00_00_FF_80)),
            (false, false, None, None)
        ]
    );
    // Transparent, and flashing (shown solid).
    read(
        &mut captions,
        &[0x0C, 0x91, 0x04, 0xC0, 0, b'c', 0x91, 0x7F, 0x60, 0, b'd'],
    );
    captions.shown(&mut texts);
    let looks: Vec<_> = texts[0]
        .spans
        .iter()
        .map(|span| (span.color, span.background))
        .collect();
    assert_eq!(
        looks,
        [(Some(0x00_55_00), None), (None, Some(0xAA_00_00_FF))]
    );
    // A new pen style starts over.
    let mut captions = Cea708::new(true);
    let styled = [0x98, 0x20, 74, 105, 0x70, 31, 0x0E];
    read(
        &mut captions,
        &[&styled[..], &[0x91, 0x30, 0x03, 0, b'a']].concat(),
    );
    read(&mut captions, &[0x98, 0x20, 74, 105, 0x70, 31, 0x01, b'b']);
    captions.shown(&mut texts);
    let looks: Vec<_> = texts[0]
        .spans
        .iter()
        .map(|span| (span.color, span.background))
        .collect();
    assert_eq!(
        looks,
        [(Some(0xFF_00_00), Some(0x00_00_FF_FF)), (None, None)]
    );
}

#[test]
fn each_code_sets_characters_are_read() {
    assert_eq!(
        written(
            SHOWN,
            &[b'a', 0x7F, 0xE9, 0x10, 0x25, 0x10, 0xA0, 0x10, 0xA1]
        ),
        ["a♪é…㏄_"]
    );
    // 16 bits.
    assert_eq!(written(SHOWN, &[0x18, 0x26, 0x3A]), ["☺"]);
    assert_eq!(written(SHOWN, &[0x18, 0xD8, 0x00]), ["_"]);
    assert_eq!(written(SHOWN, &[b'a', 0x18, 0x26]), ["a"]);
    // G2's, and the codes that take bytes after them passed over.
    assert_eq!(
        written(SHOWN, &[0x10, 0x30, 0x10, 0x7D, 0x10, 0x2A, 0x10, 0x26]),
        ["█─Š_"]
    );
    let skipped = [
        0x11, b'x', 0x19, b'x', b'x', 0x10, 0x08, b'x', 0x10, 0x10, b'x', b'x', 0x10, 0x18, b'x',
        b'x', b'x', 0x10, 0x80, b'x', b'x', b'x', b'x', 0x10, 0x88, b'x', b'x', b'x', b'x', b'x',
    ];
    assert_eq!(written(SHOWN, &[&skipped[..], b"a"].concat()), ["a"]);
    let variable = [
        0x10, 0x90, 0xC2, b'x', b'x', 0x10, 0x07, 0x93, 0x00, 0x03, b'a',
    ];
    assert_eq!(written(SHOWN, &variable), ["a"]);
    // A delay's tenths of a second, and its cancelling, passed over.
    assert_eq!(written(SHOWN, &[0x8D, b'x', 0x8E, b'a']), ["a"]);
    // A command cut short ends the block.
    assert_eq!(written(SHOWN, &[b'a', 0x92, 0]), ["a"]);
}

#[test]
fn service_ones_blocks_are_read_from_packets_however_they_come() {
    // One packet of many triplets, those not valid or of 608 passed over.
    let mut captions = Cea708::new(true);
    let mut triplets = packet(&[(1, &[&SHOWN[..], b"Hello there"].concat())]);
    triplets.insert(2, [0xFA, b'x', b'x']);
    triplets.insert(3, [0xFC, b'x', b'x']);
    triplets.insert(4, [0xFD, b'x', b'x']);
    let last = triplets.pop().unwrap();
    assert!(!triplets.iter().any(|&triplet| captions.push(triplet)));
    assert!(captions.push(last));
    assert_eq!(words(&captions), ["Hello there"]);
    // Others' services passed over, an extended one's number too; padding
    // ends it.
    let mut captions = Cea708::new(true);
    let blocks = packet(&[
        (1, &SHOWN),
        (2, b"zz"),
        (7, &[0x30, b'z']),
        (1, b"a"),
        (0, b""),
        (1, b"c"),
    ]);
    blocks.into_iter().for_each(|triplet| {
        captions.push(triplet);
    });
    assert_eq!(words(&captions), ["a"]);
    // Data before a start, none; a packet cut short read when the next
    // starts.
    let mut captions = Cea708::new(true);
    assert!(!captions.push([0xFE, 0x20, 0x41]));
    let mut cut = packet(&[(1, &[&SHOWN[..], b"ab"].concat())]);
    cut.pop();
    for triplet in cut {
        captions.push(triplet);
    }
    assert_eq!(words(&captions), [""; 0]);
    assert!(captions.push(packet(&[(2, b"z")])[0]));
    assert_eq!(words(&captions), ["a"]);
    // Nor data after a packet's end, before the next starts.
    let mut captions = Cea708::new(true);
    read(&mut captions, &[&SHOWN[..], b"a"].concat());
    let stray = [[0x00, 0x22], *b"zz", [0, 0], [0, 0], [0, 0]];
    assert!(
        !stray
            .iter()
            .any(|&[one, two]| captions.push([0xFE, one, two]))
    );
    assert_eq!(words(&captions), ["a"]);
    // A size of 0 is 128 bytes.
    let mut captions = Cea708::new(true);
    let mut long = packet(&[
        (1, &SHOWN),
        (1, &[b'a'; 31]),
        (1, &[b'b'; 31]),
        (1, &[b'c'; 31]),
    ]);
    long[0][1] = 0;
    long.extend((long.len()..64).map(|_| [0xFE, 0, 0]));
    let (last, rest) = long.split_last().unwrap();
    assert!(!rest.iter().any(|&triplet| captions.push(triplet)));
    assert!(captions.push(*last));
    assert_eq!(words(&captions)[0].len(), 32);
}

#[test]
fn triplets_are_read_in_runs_and_a_clear_drops_whats_gathered_and_shown() {
    let mut captions = Cea708::new(true);
    let shown = packet(&[(1, &[&SHOWN[..], b"a"].concat())]).concat();
    // 608's pairs among them passed over.
    assert!(captions.read(&[&[0xFC, 0x94, 0x20][..], &shown].concat()));
    assert_eq!(words(&captions), ["a"]);
    assert!(!captions.read(&[0xFA, 0, 0, 0xFC, 0x80, 0x80]));
    // Cleared after a seek, with a packet half gathered: neither it nor
    // what follows of it is a packet.
    let half = packet(&[(1, &[&SHOWN[..], b"abc"].concat())]).concat();
    captions.read(&half[..15]);
    captions.clear();
    assert_eq!(words(&captions), [""; 0]);
    let rest: Vec<u8> = [&[0, 0x29][..], &SHOWN, b"z"]
        .concat()
        .chunks(2)
        .flat_map(|pair| [0xFE, pair[0], pair[1]])
        .collect();
    assert!(!captions.read(&rest));
    assert!(!captions.read(&[0xFF, 0x01, 0x00]));
    assert_eq!(words(&captions), [""; 0]);
}

#[test]
fn a_picture_nearer_16_9_than_4_3_is_wide() {
    assert!(Cea708::is_wide((1920, 1080), 1.0));
    assert!(!Cea708::is_wide((640, 480), 1.0));
    // A DVD's, by the shape of its pixels.
    assert!(!Cea708::is_wide((720, 480), 1.0));
    assert!(Cea708::is_wide((720, 480), 32.0 / 27.0));
    assert!(!Cea708::is_wide((720, 480), 8.0 / 9.0));
    assert!(!Cea708::is_wide((1555, 1000), 1.0));
    assert!(Cea708::is_wide((1556, 1000), 1.0));
}

#[test]
fn a_window_defined_again_keeps_what_fits_and_takes_the_styles_given() {
    let mut captions = Cea708::new(true);
    read(
        &mut captions,
        &[&define(true, (2, 4), 1)[..], b"ab\rcd"].concat(),
    );
    assert_eq!(words(&captions), ["ab\ncd"]);
    // Smaller, the pen kept in it; centred.
    read(
        &mut captions,
        &[&define(true, (1, 2), 3)[..], b"x"].concat(),
    );
    assert_eq!(words(&captions), ["ax"]);
    let mut texts = Vec::new();
    captions.shown(&mut texts);
    assert_eq!(texts[0].align, Align::Center);
    // Its attributes set to wrap.
    let wrapping = [0x88, 0x01, 0x97, 0, 0, 0x40, 0];
    read(
        &mut captions,
        &[&define(true, (2, 2), 0)[..], &wrapping, b"abc"].concat(),
    );
    assert_eq!(words(&captions), ["ab\nc"]);
}
