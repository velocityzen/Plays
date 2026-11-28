use super::*;
use crate::testing::mov_text_entry;

#[test]
fn an_entry_says_where_its_text_goes_and_how_it_starts() {
    let entry = Entry::read(&mov_text_entry(CONTINUOUS_KARAOKE, [1, -1]));
    assert_eq!(
        entry,
        Entry {
            flags: CONTINUOUS_KARAOKE,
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
            bold: true,
            italic: true,
            underline: true,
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
