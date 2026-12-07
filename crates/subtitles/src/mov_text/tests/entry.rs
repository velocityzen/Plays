use super::*;
use crate::testing::{mov_text_entry, mp4_box};
use crate::webvtt::{Anchor, Line};

#[test]
fn an_entry_says_where_its_text_goes_and_how_it_starts() {
    let entry = Entry::read(&mov_text_entry(CONTINUOUS_KARAOKE, [1, -1]));
    assert_eq!(
        entry,
        Entry {
            flags: CONTINUOUS_KARAOKE,
            style: Style {
                font: 1,
                size: 18,
                ..Style::default()
            },
            ..Entry::default()
        }
    );
    let placed = |justified: [i8; 2]| {
        let entry = Entry::read(&mov_text_entry(0, justified));
        (entry.align, entry.placement)
    };
    assert_eq!(placed([0, 0]), (Align::Left, Placement::Top));
    assert_eq!(placed([-1, 1]), (Align::Right, Placement::Middle));
    assert_eq!(placed([1, -1]), (Align::Center, Placement::Bottom));
    // Neither: as FFmpeg's decoder has it.
    assert_eq!(placed([5, 5]), (Align::Center, Placement::Bottom));
    let mut fields = mov_text_entry(0, [0, 0]);
    fields[6..10].copy_from_slice(&[1, 2, 3, 4]);
    fields[10..18].copy_from_slice(&[0, 1, 0, 2, 0, 3, 0xFF, 0xFC]);
    // Its face: bold, italic and underlined; its color.
    fields[24] = 7;
    fields[26..30].copy_from_slice(&[0xFF, 0, 0, 0x80]);
    let entry = Entry::read(&fields);
    assert_eq!(entry.background, 0x0102_0304);
    assert_eq!(entry.text_box, [1, 2, 3, -4]);
    assert_eq!(
        entry.style,
        Style {
            font: 1,
            bold: true,
            italic: true,
            underline: true,
            size: 18,
            color: 0xFF00_0080,
        }
    );
    for face in [1, 2, 4] {
        fields[24] = face;
        let style = Entry::read(&fields).style;
        let faced = [style.bold, style.italic, style.underline];
        assert_eq!(faced, [face == 1, face == 2, face == 4]);
    }
    // Cut short of its default style's end.
    assert_eq!(Entry::read(&fields[..29]), Entry::default());
    assert_eq!(Entry::read(&fields[..30]).style.color, 0xFF00_0080);
    assert_eq!(Entry::read(&[]), Entry::default());
}

#[test]
fn an_entrys_fonts_are_those_its_font_table_counts_and_has_room_for() {
    let with = |boxes: &[Vec<u8>]| {
        let mut fields = mov_text_entry(0, [0, 0]);
        fields.truncate(30);
        fields.extend(boxes.concat());
        Entry::read(&fields)
    };
    let table = |count: u16, fonts: &[(u16, &str)]| {
        let fonts = fonts.iter().flat_map(|(id, name)| {
            let length = u8::try_from(name.len()).unwrap();
            [&id.to_be_bytes()[..], &[length], name.as_bytes()].concat()
        });
        let content: Vec<u8> = count.to_be_bytes().into_iter().chain(fonts).collect();
        mp4_box(b"ftab", &content)
    };
    let fonts = [(1, "Serif"), (7, "Mono")];
    let entry = with(&[table(2, &fonts)]);
    assert_eq!(entry.fonts, [(1, "Serif".into()), (7, "Mono".into())]);
    assert_eq!(entry.font(7).map(|name| &**name), Some("Mono"));
    assert_eq!(entry.font(2), None);
    assert_eq!(with(&[table(1, &fonts)]).fonts, [(1, "Serif".into())]);
    // After another box.
    let after = with(&[mp4_box(b"free", &[0; 3]), table(2, &fonts)]);
    assert_eq!(after.fonts, entry.fonts);
    // More than it has room for: those it has, the last cut short.
    let mut cut = table(3, &[(1, "Serif"), (7, "Mono"), (9, "Gone")]);
    cut.truncate(cut.len() - 1);
    let size = u32::try_from(cut.len()).unwrap();
    cut[..4].copy_from_slice(&size.to_be_bytes());
    assert_eq!(with(&[cut]).fonts, entry.fonts);
    assert_eq!(with(&[]).fonts, []);
    assert_eq!(with(&[mp4_box(b"ftab", &[0])]).fonts, []);
    // Names not in UTF-8, replaced.
    let latin = with(&[mp4_box(b"ftab", &[0, 1, 0, 3, 2, b'E', 0xE9])]);
    assert_eq!(latin.fonts, [(3, "E\u{FFFD}".into())]);
}

/// An entry of `flags`, justified as `justified` says, on a picture
/// 640 × 480, its region its bottom half.
fn framed(flags: u32, justified: [i8; 2]) -> Entry {
    Entry {
        frame: Some(Frame {
            picture: (640.0, 480.0),
            region: [0.0, 240.0, 640.0, 240.0],
        }),
        ..Entry::read(&mov_text_entry(flags, justified))
    }
}

/// Where `entry` puts `text_box`, still: its line, left and width, and
/// box.
fn placed(entry: &Entry, text_box: [i16; 4]) -> Option<(Line, (f32, f32), [f32; 4])> {
    let (cue_box, text_box) = entry.placed(text_box, (Some(2.0), 0.0, 0.0))?;
    assert_eq!((cue_box.align, cue_box.region), (entry.align, None));
    assert_eq!(text_box.marquee, None);
    Some((cue_box.line?, cue_box.across?, text_box.rect))
}

#[test]
fn a_text_box_is_placed_in_its_region_on_the_picture_as_its_entry_justifies_it() {
    // From its region's top left: a tenth in from each side, 48 down to
    // 192.
    let text_box = [48, 64, 192, 576];
    let rect = [0.1, 0.6, 0.9, 0.9];
    let line = |at, anchor| Line::Share { at, anchor };
    let justified = [
        ([0, 0], line(0.6, Anchor::Start)),
        ([1, 1], line(0.75, Anchor::Center)),
        ([-1, -1], line(0.9, Anchor::End)),
    ];
    for (justified, line) in justified {
        let entry = framed(0, justified);
        assert_eq!(
            placed(&entry, text_box),
            Some((line, (0.1, 0.8), rect)),
            "{justified:?}"
        );
    }
    // An empty box is its region; an empty region, nowhere.
    let entry = framed(0, [1, -1]);
    let region = Some((
        Line::Share {
            at: 1.0,
            anchor: Anchor::End,
        },
        (0.0, 1.0),
        [0.0, 0.5, 1.0, 1.0],
    ));
    for empty in [
        [0; 4],
        [48, 64, 48, 576],
        [48, 64, 192, 64],
        [192, 576, 48, 64],
    ] {
        assert_eq!(placed(&entry, empty), region, "{empty:?}");
    }
    let sized = |region| Entry {
        frame: Some(Frame {
            picture: (640.0, 480.0),
            region,
        }),
        ..entry.clone()
    };
    assert_eq!(placed(&sized([0.0, 240.0, 0.0, 240.0]), [0; 4]), None);
    assert_eq!(placed(&sized([0.0, 240.0, 640.0, 0.0]), [0; 4]), None);
    assert!(placed(&sized([0.0, 0.0, 0.0, 0.0]), text_box).is_some());
    // A region moved right, its box and itself with it.
    let moved = sized([64.0, 240.0, 320.0, 240.0]);
    let [left, top, right, bottom] = placed(&moved, text_box).unwrap().2;
    assert_eq!([left, top, right, bottom], [0.2, 0.6, 1.0, 0.9]);
    let [left, top, right, bottom] = placed(&moved, [0; 4]).unwrap().2;
    assert_eq!([left, top, right, bottom], [0.1, 0.5, 0.6, 1.0]);
    // Of a picture of no size, or where it isn't known: nowhere.
    for picture in [(0.0, 480.0), (640.0, 0.0)] {
        let flat = Entry {
            frame: Some(Frame {
                picture,
                region: [0.0, 0.0, 640.0, 480.0],
            }),
            ..entry.clone()
        };
        assert_eq!(placed(&flat, text_box), None, "{picture:?}");
    }
    assert_eq!(
        Entry::default().placed(text_box, (Some(2.0), 0.0, 0.0)),
        None
    );
}

#[test]
fn a_region_at_the_top_left_shorter_than_the_picture_goes_back_to_its_bottom() {
    let framed = |region| Entry {
        frame: Some(Frame {
            picture: (640.0, 480.0),
            region,
        }),
        ..framed(0, [1, -1])
    };
    let bottom = Line::Share {
        at: 1.0,
        anchor: Anchor::End,
    };
    // A band a fifth as tall, as a remux leaves it: at the bottom, its
    // box with it.
    let band = framed([0.0, 0.0, 640.0, 96.0]);
    let at_the_bottom = Some((bottom, (0.0, 1.0), [0.0, 0.8, 1.0, 1.0]));
    assert_eq!(placed(&band, [0; 4]), at_the_bottom);
    assert_eq!(placed(&band, [0, 0, 96, 640]), at_the_bottom);
    assert_eq!(
        placed(&band, [48, 64, 96, 576]).unwrap().2,
        [0.1, 0.9, 0.9, 1.0]
    );
    // Narrower too, in the middle.
    let narrow = framed([0.0, 0.0, 320.0, 96.0]);
    assert_eq!(placed(&narrow, [0; 4]).unwrap().2, [0.25, 0.8, 0.75, 1.0]);
    // Moved down or across, or as tall as the picture, it stays where it
    // is.
    let stays = [
        ([0.0, 48.0, 640.0, 96.0], [0.0, 0.1, 1.0, 0.3]),
        ([64.0, 0.0, 320.0, 96.0], [0.1, 0.0, 0.6, 0.2]),
        ([0.0, 0.0, 320.0, 480.0], [0.0, 0.0, 0.5, 1.0]),
    ];
    for (region, rect) in stays {
        assert_eq!(
            placed(&framed(region), [0; 4]).unwrap().2,
            rect,
            "{region:?}"
        );
    }
    // As does one of no size, its box placed from the top left.
    let text_box = [48, 64, 192, 576];
    for region in [[0.0; 4], [0.0, 0.0, 0.0, 96.0], [0.0, 0.0, 640.0, 0.0]] {
        assert_eq!(
            placed(&framed(region), text_box).unwrap().2,
            [0.1, 0.1, 0.9, 0.4],
            "{region:?}"
        );
    }
}

#[test]
fn text_scrolls_through_its_box_as_its_entrys_display_flags_say() {
    let marquee = |flags: u32, timing| {
        let (_, text_box) = framed(flags, [1, -1]).placed([0; 4], timing)?;
        text_box.marquee
    };
    // A sample 2 seconds long, its cue half a second into it, held still
    // half a second.
    let timing = (Some(2.0), 0.5, 0.5);
    let ways = [
        (0, ScrollDirection::Up),
        (0x80, ScrollDirection::Left),
        (0x100, ScrollDirection::Down),
        (0x180, ScrollDirection::Right),
    ];
    for (way, direction) in ways {
        assert_eq!(
            marquee(SCROLL_IN | way, timing),
            Some(Marquee {
                direction,
                scrolls: (true, false),
                delay: 0.25,
                length: 2.0,
                from: 0.25,
                at: 0.25,
            }),
            "{way:#x}"
        );
    }
    let scrolls = |flags| marquee(flags, timing).map(|marquee| marquee.scrolls);
    assert_eq!(scrolls(SCROLL_OUT), Some((false, true)));
    assert_eq!(scrolls(SCROLL_IN | SCROLL_OUT), Some((true, true)));
    assert_eq!(scrolls(0x180), None, "a way, but neither in nor out");
    // Held longer than it shows, it's held throughout.
    let held = marquee(SCROLL_IN, (Some(2.0), 0.0, 3.0)).unwrap();
    assert_eq!(held.delay, 1.0);
    // Open, or of no length, it doesn't scroll.
    assert_eq!(marquee(SCROLL_IN, (None, 0.0, 0.0)), None);
    assert_eq!(marquee(SCROLL_IN, (Some(0.0), 0.0, 0.0)), None);
}
