use hegel::TestCase;
use hegel::generators::{self as gs, Generator};

use super::*;
use crate::testing::mp4_box;

/// An entry's fields as they're written, and what's read of them: its
/// display flags, justification across and down, background, text box,
/// default style and fonts.
type Written = (u32, [i8; 2], u32, [i16; 4], Style, Vec<(u16, Vec<u8>)>);

#[hegel::composite]
fn written(tc: &TestCase) -> Written {
    let style = Style {
        font: tc.draw(gs::integers::<u16>()),
        bold: tc.draw(gs::booleans()),
        italic: tc.draw(gs::booleans()),
        underline: tc.draw(gs::booleans()),
        size: tc.draw(gs::integers::<u8>()),
        color: tc.draw(gs::integers::<u32>()),
    };
    // A name of any letters, or any bytes, UTF-8 or not.
    let name = hegel::one_of!(
        gs::text().max_size(60).map(String::into_bytes),
        gs::binary().max_size(255)
    );
    let font = hegel::tuples!(gs::integers::<u16>(), name);
    (
        tc.draw(gs::integers::<u32>()),
        [tc.draw(gs::integers::<i8>()), tc.draw(gs::integers::<i8>())],
        tc.draw(gs::integers::<u32>()),
        tc.draw(gs::arrays::<_, i16, 4>(gs::integers::<i16>())),
        style,
        tc.draw(gs::vecs(font).max_size(4)),
    )
}

/// The fields of `written`, from its display flags on.
fn fields((flags, justified, background, text_box, style, fonts): &Written) -> Vec<u8> {
    let face = u8::from(style.bold) | u8::from(style.italic) << 1 | u8::from(style.underline) << 2;
    let table: Vec<u8> = fonts
        .iter()
        .flat_map(|(id, name)| {
            let length = u8::try_from(name.len()).unwrap();
            [&id.to_be_bytes()[..], &[length], name].concat()
        })
        .collect();
    let count = u16::try_from(fonts.len()).unwrap().to_be_bytes();
    [
        &flags.to_be_bytes()[..],
        &justified.map(i8::cast_unsigned),
        &background.to_be_bytes(),
        &text_box.map(i16::to_be_bytes).concat(),
        &[0; 4],
        &style.font.to_be_bytes(),
        &[face, style.size],
        &style.color.to_be_bytes(),
        &mp4_box(b"ftab", &[&count[..], &table].concat()),
    ]
    .concat()
}

#[hegel::test]
fn an_entrys_fields_read_back_as_written(tc: TestCase) {
    let written = tc.draw(written());
    let entry = Entry::read(&fields(&written));
    let (flags, [across, down], background, text_box, style, fonts) = written;
    assert_eq!(
        (entry.flags, entry.background, entry.text_box, entry.style),
        (flags, background, text_box, style)
    );
    let placement = match down {
        0 => Placement::Top,
        1 => Placement::Middle,
        _ => Placement::Bottom,
    };
    let align = match across {
        0 => Align::Left,
        -1 => Align::Right,
        _ => Align::Center,
    };
    assert_eq!((entry.placement, entry.align), (placement, align));
    let read: Vec<(u16, String)> = entry
        .fonts
        .iter()
        .map(|(id, name)| (*id, name.to_string()))
        .collect();
    // Bytes that aren't UTF-8 replaced.
    let fonts: Vec<(u16, String)> = fonts
        .iter()
        .map(|(id, name)| (*id, String::from_utf8_lossy(name).into_owned()))
        .collect();
    assert_eq!(read, fonts);
    for (id, name) in &fonts {
        // The first of an ID's.
        let first = fonts.iter().find(|(known, _)| known == id).unwrap();
        assert_eq!(
            entry.font(*id).map(|name| &**name),
            Some(first.1.as_str()),
            "{name}"
        );
    }
}

#[hegel::test]
fn any_fields_are_an_entry_its_default_where_theyre_too_few(tc: TestCase) {
    let fields = tc.draw(gs::binary().max_size(80));
    let entry = Entry::read(&fields);
    if fields.len() < 30 {
        assert_eq!(entry, Entry::default());
    }
    assert!(entry.fonts.len() <= fields.len() / 3);
    assert_eq!(entry.frame, None);
}

#[hegel::test]
fn a_placed_box_is_on_its_picture_its_text_lined_up_in_it(tc: TestCase) {
    let mut entry = Entry::read(&fields(&tc.draw(written())));
    // Moved in 16.16, as a movie's track headers have it, and whole
    // pixels big.
    let fixed = |least: i32, most: i32| {
        let fixed = tc.draw(
            gs::integers::<i32>()
                .min_value(least << 16)
                .max_value(most << 16),
        );
        f64::from(fixed) / 65_536.0
    };
    let whole =
        |least: u16| f64::from(tc.draw(gs::integers::<u16>().min_value(least).max_value(4000)));
    entry.frame = Some(Frame {
        picture: (whole(1), whole(1)),
        region: [fixed(-500, 4000), fixed(-500, 4000), whole(0), whole(0)],
    });
    let text_box = tc.draw(gs::arrays::<_, i16, 4>(gs::integers::<i16>()));
    let length = tc.draw(gs::optional(
        gs::floats::<f64>().min_value(0.0).max_value(60.0),
    ));
    let from = tc.draw(gs::floats::<f64>().min_value(0.0).max_value(60.0));
    let delay = tc.draw(gs::floats::<f64>().min_value(0.0).max_value(60.0));
    let placed = entry.placed(text_box, (length, from, delay));
    // In its box, or where that's empty its region; none where both are.
    let [box_top, box_left, box_bottom, box_right] = text_box;
    let [.., wide, high] = entry.frame.unwrap().region;
    assert_eq!(
        placed.is_some(),
        box_right > box_left && box_bottom > box_top || wide > 0.0 && high > 0.0,
        "{text_box:?} in {:?}",
        entry.frame
    );
    let Some((cue_box, placed)) = placed else {
        return;
    };
    let [left, top, right, bottom] = placed.rect;
    assert!(left < right && top < bottom, "{:?}", placed.rect);
    let (from_left, wide) = cue_box.across.unwrap();
    assert_eq!(from_left, left);
    // Worked out in 64 bits, then 32.
    let most = left.abs().max(right.abs()).max(1.0);
    assert!((wide - (right - left)).abs() <= 4.0 * f32::EPSILON * most);
    assert_eq!(cue_box.align, entry.align);
    let Some(Line::Share { at, .. }) = cue_box.line else {
        panic!("placed down by a share");
    };
    assert!(top <= at && at <= bottom);
    let scrolls = entry.flags & (SCROLL_IN | SCROLL_OUT) != 0;
    let marquee = placed.marquee;
    assert_eq!(
        marquee.is_some(),
        scrolls && length.is_some_and(|length| length > 0.0)
    );
    if let Some(marquee) = marquee {
        assert!((0.0..=1.0).contains(&marquee.delay));
        assert_eq!(marquee.from, marquee.at);
    }
}
