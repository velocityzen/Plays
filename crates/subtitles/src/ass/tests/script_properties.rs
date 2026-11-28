use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::ass::testing::FORMAT_LINE;

#[hegel::test]
fn whole_numbers_read_back_as_written_in_decimal_or_hex(tc: TestCase) {
    let number = tc.draw(gs::integers::<i32>());
    let hex = number.cast_unsigned();
    assert_eq!(integer(&number.to_string()), number);
    assert_eq!(integer(&format!(" {number}x")), number);
    assert_eq!(integer(&format!("&H{hex:X}")), number);
    assert_eq!(integer(&format!("&h{hex:08x}&")), number);
    assert_eq!(integer(&format!("0x{hex:X}")), number);
}

#[hegel::test]
fn ssas_alignments_are_a_keypads_read_back(tc: TestCase) {
    let keypad = tc.draw(gs::integers::<u8>().min_value(1).max_value(9));
    let across = (keypad - 1) % 3 + 1;
    let legacy = match (keypad - 1) / 3 {
        0 => across,
        1 => across + 8,
        _ => across + 4,
    };
    assert_eq!(from_legacy(legacy), keypad);
}

#[hegel::test]
fn a_style_line_reads_back_as_written(tc: TestCase) {
    let name = tc.draw(gs::from_regex(r"[A-Za-z][A-Za-z0-9 ]{0,8}[A-Za-z0-9]").fullmatch(true));
    let font = tc.draw(gs::from_regex(r"[A-Za-z][A-Za-z ]{0,10}[A-Za-z]").fullmatch(true));
    let whole = || gs::integers::<u16>().max_value(500);
    let size = tc.draw(whole());
    let colors = tc.draw(gs::arrays::<_, u32, 4>(gs::integers::<u32>()));
    let faces = tc.draw(gs::arrays::<_, bool, 4>(gs::booleans()));
    let [outline, shadow, scale_x, scale_y, spacing] = [(); 5].map(|()| tc.draw(whole()));
    let border = tc.draw(gs::sampled_from(vec![1, 3]));
    let alignment = tc.draw(gs::integers::<u8>().min_value(1).max_value(9));
    let margins = tc.draw(gs::arrays::<_, u16, 3>(whole()));
    let [fill, secondary, outline_color, back] = colors.map(|color| format!("&H{color:08X}"));
    let [bold, italic, underline, strikeout] = faces.map(|on| if on { "-1" } else { "0" });
    let [left, right, vertical] = margins;
    let script = Script::parse(&format!(
        "[Script Info]\nPlayResX: 1280\nPlayResY: 720\n\n[V4+ Styles]\n{FORMAT_LINE}\n\
         Style: {name},{font},{size},{fill},{secondary},{outline_color},{back},{bold},{italic},{underline},{strikeout},\
         {scale_x},{scale_y},{spacing},0,{border},{outline},{shadow},{alignment},{left},{right},{vertical},1\n"
    ));
    let style = script.style(&name);
    let rgba = |code: u32| {
        let [red, green, blue, alpha] = code.to_le_bytes();
        u32::from_be_bytes([red, green, blue, 255 - alpha])
    };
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
        colors.map(rgba)
    );
    assert_eq!(
        [style.bold, style.italic, style.underline, style.strikeout],
        faces
    );
    assert_eq!(
        [style.outline, style.shadow, style.spacing],
        [outline, shadow, spacing].map(f32::from)
    );
    assert_eq!(
        style.scale,
        [scale_x, scale_y].map(|scale| f32::from(scale) / 100.0)
    );
    assert_eq!(style.alignment, alignment);
    assert_eq!(style.margins, margins.map(f32::from));
    assert_eq!(script.canvas, (1280.0, 720.0));
}

#[hegel::test]
fn any_header_is_a_script_on_a_canvas(tc: TestCase) {
    let width = tc.draw(gs::integers::<i64>());
    let height = tc.draw(gs::integers::<i64>());
    let rest = tc.draw(gs::text().max_size(60));
    let script = Script::parse(&format!(
        "[Script Info]\nPlayResX: {width}\nPlayResY: {height}\n{rest}\n[V4+ Styles]\n{rest}"
    ));
    let (across, down) = script.canvas;
    assert!(across >= 1.0 && down >= 1.0 && across.is_finite() && down.is_finite());
    let style = script.style("Default");
    assert!((1..=9).contains(&style.alignment));
    let any = Script::parse(&tc.draw(gs::text().max_size(100)));
    assert!(any.canvas.0 >= 1.0 && any.canvas.1 >= 1.0);
}
