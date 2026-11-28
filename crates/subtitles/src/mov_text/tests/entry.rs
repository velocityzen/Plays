use super::*;
use crate::testing::{mov_text_entry, mp4_box};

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
    // Its face: bold, italic and underlined; its color.
    fields[24] = 7;
    fields[26..30].copy_from_slice(&[0xFF, 0, 0, 0x80]);
    let entry = Entry::read(&fields);
    assert_eq!(entry.background, 0x0102_0304);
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
