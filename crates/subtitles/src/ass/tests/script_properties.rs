use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::ass::testing::FORMAT_LINE;

/// Any whole number, in decimal or hex, past 32 bits too, which wrap: its
/// low 32 bits.
#[hegel::test]
fn whole_numbers_read_back_as_written_in_decimal_or_hex(tc: TestCase) {
    let number = tc.draw(gs::integers::<i64>());
    let wrapped = number as i32;
    let hex = number.cast_unsigned();
    assert_eq!(integer(&number.to_string()), wrapped);
    assert_eq!(integer(&format!(" {number}x")), wrapped);
    assert_eq!(integer(&format!("&H{hex:X}")), wrapped);
    assert_eq!(integer(&format!("&h{hex:016x}&")), wrapped);
    assert_eq!(integer(&format!("0x{hex:X}")), wrapped);
    assert_eq!(integer(&format!("0X{hex:x}")), wrapped);
}

#[test]
fn ssas_alignments_are_a_keypads_read_back() {
    for keypad in 1..=9 {
        let across = (keypad - 1) % 3 + 1;
        let legacy = match (keypad - 1) / 3 {
            0 => across,
            1 => across + 8,
            _ => across + 4,
        };
        assert_eq!(from_legacy(legacy), keypad);
    }
}

#[hegel::test]
fn a_style_line_reads_back_as_written(tc: TestCase) {
    let name = tc.draw(gs::from_regex(r"[A-Za-z][A-Za-z0-9 ]{0,8}[A-Za-z0-9]").fullmatch(true));
    let font = tc.draw(gs::from_regex(r"[A-Za-z][A-Za-z ]{0,10}[A-Za-z]").fullmatch(true));
    // A leading `@` is vertical text.
    let vertical = if tc.draw(gs::booleans()) { "@" } else { "" };
    let whole = || gs::integers::<i16>();
    let size = tc.draw(whole());
    // Colors as `&HAABBGGRR`, its alpha 0 for opaque.
    let colors = tc.draw(gs::arrays::<_, [u8; 4], 4>(gs::arrays::<_, u8, 4>(
        gs::integers::<u8>(),
    )));
    let faces = tc.draw(gs::arrays::<_, bool, 4>(gs::booleans()));
    let [outline, shadow, scale_x, scale_y, spacing] = [(); 5].map(|()| tc.draw(whole()));
    let angle = tc.draw(gs::floats::<f32>().min_value(f32::MIN).max_value(f32::MAX));
    let border = tc.draw(hegel::one_of!(
        gs::integers::<i32>().min_value(0).max_value(5),
        gs::integers::<i32>()
    ));
    let alignment = tc.draw(hegel::one_of!(
        gs::integers::<i32>().min_value(1).max_value(9),
        gs::integers::<i32>()
    ));
    let margins = tc.draw(gs::arrays::<_, i16, 3>(whole()));
    let [fill, secondary, outline_color, back] =
        colors.map(|[r, g, b, a]| format!("&H{a:02X}{b:02X}{g:02X}{r:02X}"));
    let [bold, italic, underline, strikeout] = faces.map(|on| if on { "-1" } else { "0" });
    let [left, right, margin_vertical] = margins;
    let script = Script::parse(&format!(
        "[Script Info]\nPlayResX: 1280\nPlayResY: 720\n\n[V4+ Styles]\n{FORMAT_LINE}\n\
         Style: {name},{vertical}{font},{size},{fill},{secondary},{outline_color},{back},{bold},{italic},{underline},{strikeout},\
         {scale_x},{scale_y},{spacing},{angle},{border},{outline},{shadow},{alignment},{left},{right},{margin_vertical},1\n"
    ));
    let style = script.style(&name);
    assert_eq!(style.name, name);
    assert_eq!(&*style.font, font.as_str());
    assert_eq!(style.size, f32::from(size));
    assert_eq!(
        [
            style.fill,
            style.secondary,
            style.outline_color,
            style.shadow_color
        ],
        colors.map(|[r, g, b, a]| u32::from_be_bytes([r, g, b, 255 - a]))
    );
    assert_eq!(
        [style.bold, style.italic, style.underline, style.strikeout],
        faces
    );
    // None less than none.
    assert_eq!(
        [style.outline, style.shadow, style.spacing],
        [outline, shadow, spacing].map(|n| f32::from(n).max(0.0))
    );
    assert_eq!(
        style.scale,
        [scale_x, scale_y].map(|scale| f32::from(scale).max(0.0) / 100.0)
    );
    assert_eq!(style.angle.to_bits(), angle.to_bits(), "{angle}");
    let border_style = match border {
        3 => BorderStyle::Box,
        4 => BorderStyle::Back,
        _ => BorderStyle::Outline,
    };
    assert_eq!(style.border_style, border_style, "{border}");
    // A keypad's place; outside it, one in its absolute value's column.
    assert!((1..=9).contains(&style.alignment), "{alignment}");
    if (1..=9).contains(&alignment) {
        assert_eq!(i32::from(style.alignment), alignment);
    } else if alignment != 0 && alignment != i32::MIN {
        let column = |n: u32| (n - 1) % 3;
        assert_eq!(
            column(u32::from(style.alignment)),
            column(alignment.unsigned_abs()),
            "{alignment}"
        );
    }
    assert_eq!(style.margins, margins.map(f32::from));
    assert_eq!(script.canvas, (1280.0, 720.0));
}

/// Any header is drawn on a canvas: the one it says, if it says a size a
/// script can be drawn on each way, libass's if neither.
#[hegel::test]
fn any_header_is_a_script_on_a_canvas(tc: TestCase) {
    let size = || {
        hegel::one_of!(
            gs::integers::<i64>().min_value(1).max_value(65_536),
            gs::integers::<i64>()
        )
    };
    let (width, height) = (tc.draw(size()), tc.draw(size()));
    let rest = tc.draw(gs::text().max_size(60));
    let script = Script::parse(&format!(
        "[Script Info]\nPlayResX: {width}\nPlayResY: {height}\n{rest}\n[V4+ Styles]\n{rest}"
    ));
    let (across, down) = script.canvas;
    assert!(across >= 1.0 && down >= 1.0 && across.is_finite() && down.is_finite());
    // As read, wrapped to 32 bits, unless the rest says another.
    let fits = |size: i64| (1..=65_536).contains(&(size as i32));
    if !rest.to_lowercase().contains("playres") {
        match (fits(width), fits(height)) {
            (true, true) => assert_eq!(script.canvas, (width as i32 as f32, height as i32 as f32)),
            (false, false) => assert_eq!(script.canvas, CANVAS),
            _ => {}
        }
    }
    let style = script.style("Default");
    assert!((1..=9).contains(&style.alignment));
    let any = Script::parse(&tc.draw(gs::text().max_size(100)));
    assert!(any.canvas.0 >= 1.0 && any.canvas.1 >= 1.0);
}
