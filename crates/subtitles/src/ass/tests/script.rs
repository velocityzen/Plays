use super::*;
use crate::ass::{Dialogue, parse};
use crate::cue::{Look, Placement, Text};

const FORMAT_LINE: &str = "Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, \
                           OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, \
                           ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, \
                           MarginL, MarginR, MarginV, Encoding";

/// A script 640 × 360 with a Default style and a boxed, bold Sign style.
fn script() -> Script {
    Script::parse(&format!(
        "[Script Info]\nScriptType: v4.00+\nPlayResX: 640\nPlayResY: 360\n\n\
         [V4+ Styles]\n{FORMAT_LINE}\n\
         Style: Default,Arial,20,&H00FFFFFF,&H000000FF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,1.5,2,10,12,14,1\n\
         Style: Sign,Georgia,30,&H0000FFFF,&H000000FF,&H00FF0000,&H00000000,-1,1,1,0,100,100,0,0,3,1,0,8,5,6,7,1\n"
    ))
}

/// `text` as a line of `script` in the style `style`, with margins of
/// its own.
fn line(script: &Script, style: &str, margins: [u32; 3], text: &str) -> Text {
    let [left, right, vertical] = margins;
    let source = format!("0,0,{style},,{left},{right},{vertical},,{text}");
    let dialogue = Dialogue::parse(&source);
    parse(dialogue.text, Some((script, &dialogue))).unwrap()
}

fn look(text: &Text, at: usize) -> Look {
    text.spans[at].look.unwrap()
}

#[test]
fn a_scripts_header_sets_its_canvas_and_styles() {
    let script = script();
    assert_eq!(script.canvas, (640.0, 360.0));

    let text = line(&script, "Default", [0; 3], "Hello");
    let styled = text.styled.as_ref().unwrap();
    assert_eq!(
        (
            styled.canvas,
            styled.alignment,
            styled.margins,
            styled.position
        ),
        ((640.0, 360.0), 2, [10.0, 12.0, 14.0], None)
    );
    assert_eq!(
        (
            &*styled.font,
            styled.size,
            styled.outline,
            styled.shadow,
            styled.boxed
        ),
        ("Arial", 20.0, 2.0, 1.5, false)
    );
    assert_eq!(
        look(&text, 0),
        Look {
            fill: 0xffff_ffff,
            secondary: 0xff00_00ff,
            outline: 0x0000_00ff,
            // &H80: half see-through.
            shadow: 0x0000_007f,
            underline: false,
            strikeout: false,
            karaoke: None,
        }
    );
    assert!(!text.spans[0].italic && !text.spans[0].bold);
    assert_eq!(text.placement, Placement::Bottom);

    // Margins a line gives are its own, the others its style's.
    let sign = line(&script, "Sign", [0, 0, 40], "Sign");
    let styled = sign.styled.as_ref().unwrap();
    assert_eq!(
        (
            &*styled.font,
            styled.alignment,
            styled.margins,
            styled.boxed
        ),
        ("Georgia", 8, [5.0, 6.0, 40.0], true)
    );
    assert_eq!(sign.placement, Placement::Top);
    assert!(sign.spans[0].bold && sign.spans[0].italic);
    let look = look(&sign, 0);
    assert_eq!((look.fill, look.outline), (0xffff_00ff, 0x0000_ffff));
    assert!(look.underline && !look.strikeout);

    // A style is named in its case, with leading `*`s, Default in any
    // case; one it doesn't have is its Default.
    for (name, font, size) in [
        ("**Sign", "Georgia", 30.0),
        ("sign", "Arial", 20.0),
        ("DEFAULT", "Arial", 20.0),
        ("Missing", "Arial", 20.0),
    ] {
        let styled = line(&script, name, [0; 3], "x").styled.unwrap();
        assert_eq!((&*styled.font, styled.size), (font, size), "{name}");
    }
}

#[test]
fn a_header_without_sizes_or_styles_is_taken_as_libass_takes_it() {
    let canvas = |info: &str| Script::parse(&format!("[Script Info]\n{info}")).canvas;
    assert_eq!(canvas(""), (384.0, 288.0));
    assert_eq!(canvas("PlayResX: 640"), (640.0, 480.0));
    assert_eq!(canvas("PlayResX: 1280"), (1280.0, 1024.0));
    assert_eq!(canvas("PlayResY: 480"), (640.0, 480.0));
    assert_eq!(canvas("PlayResY: 1024"), (1280.0, 1024.0));
    assert_eq!(canvas("PlayResX: 0\nPlayResY: -5"), (384.0, 288.0));
    assert_eq!(canvas("PlayResX: 70000"), (384.0, 288.0));
    // In whole numbers, as libass works them out.
    assert_eq!(canvas("PlayResX: 1366"), (1366.0, 1024.0));
    assert_eq!(canvas("PlayResY: 1080"), (1440.0, 1080.0));
    assert_eq!(canvas("PlayResX: 640.7"), (640.0, 480.0));
    assert_eq!(canvas("PlayResX: &H280\nPlayResY: 0x168"), (640.0, 360.0));
    assert_eq!(canvas("PlayResX: 1"), (1.0, 1.0));
    assert_eq!(canvas("PlayResY: 1022"), (1362.0, 1022.0));

    let script = Script::parse("");
    let text = line(&script, "Default", [0; 3], "x");
    let styled = text.styled.as_ref().unwrap();
    assert_eq!(
        (
            &*styled.font,
            styled.size,
            styled.alignment,
            styled.margins,
            styled.outline,
            styled.shadow
        ),
        ("Arial", 18.0, 2, [20.0; 3], 2.0, 3.0)
    );
    assert_eq!(look(&text, 0).secondary, 0x00ff_ffff);
}

#[test]
fn an_ssa_header_is_read_in_its_own_terms() {
    let script = Script::parse(
        "[Script Info]\nScriptType: v4.00\n\n[V4 Styles]\n\
         Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, TertiaryColour, \
         BackColour, Bold, Italic, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, \
         MarginV, AlphaLevel, Encoding\n\
         Style: Default,Tahoma,24,255,65535,16711680,0,-1,0,1,2,1,6,10,10,10,0,0\n",
    );
    let text = line(&script, "Default", [0; 3], "x");
    let look = look(&text, 0);
    // Decimal colors, blue-green-red, opaque; the outline's is the back
    // color, not the tertiary one, and the shadow is half see-through.
    assert_eq!(
        (look.fill, look.secondary, look.outline, look.shadow),
        (0xff00_00ff, 0xffff_00ff, 0x0000_00ff, 0x0000_007f)
    );
    assert!(text.spans[0].bold);
    // SSA's 6 is the top center.
    assert_eq!(text.styled.unwrap().alignment, 8);

    let legacy = |n: u8| {
        let script = Script::parse(&format!(
            "[V4 Styles]\nFormat: Name, Alignment\nStyle: Default,{n}"
        ));
        line(&script, "Default", [0; 3], "x")
            .styled
            .unwrap()
            .alignment
    };
    let keypad: Vec<u8> = [1, 2, 3, 9, 10, 11, 5, 6, 7].map(legacy).into();
    assert_eq!(keypad, [1, 2, 3, 4, 5, 6, 7, 8, 9]);
    // Those SSA has no place for, as VSFilter takes them.
    assert_eq!((legacy(4), legacy(8)), (6, 3));
}

#[test]
fn ssa_colors_are_as_see_through_as_its_alpha_level_says() {
    let look = |alpha_level: &str| {
        let script = Script::parse(&format!(
            "[V4 Styles]\n\
             Style: Default,Tahoma,24,&H00FFFFFF,&H4000FFFF,&H00FF0000,&H00332211,0,0,1,2,1,2,\
             10,10,10{alpha_level}\n"
        ));
        let look = look(&line(&script, "Default", [0; 3], "x"), 0);
        (look.fill, look.secondary, look.outline, look.shadow)
    };
    // The fill, its secondary and its outline (the back color) take it;
    // the shadow is half see-through whatever it says.
    assert_eq!(
        look(",64,0"),
        (0xffff_ffbf, 0xffff_00bf, 0x1122_33bf, 0x1122_337f)
    );
    // Nothing is 0.
    for zero in [",0,0", ",,0"] {
        assert_eq!(
            look(zero),
            (0xffff_ffff, 0xffff_00ff, 0x1122_33ff, 0x1122_337f)
        );
    }
    // As far as it goes.
    assert_eq!(look(",300,0").0, 0xffff_ff00);
    assert_eq!(look(",-5,0").0, 0xffff_ffff);
    // Without it, the colors' own.
    assert_eq!(
        look(""),
        (0xffff_ffff, 0xffff_00bf, 0x1122_33ff, 0x1122_337f)
    );
}

#[test]
fn a_style_line_without_a_format_is_read_in_its_formats_fields() {
    // SSA's: no underline, strikeout, scales, spacing or angle.
    let script = Script::parse(
        "[V4 Styles]\n\
         Style: Default,Tahoma,24,255,65535,16711680,0,-1,1,1,3,1.5,6,10,20,30,0,0\n",
    );
    let text = line(&script, "Default", [0; 3], "x");
    let styled = text.styled.as_ref().unwrap();
    assert_eq!(
        (
            &*styled.font,
            styled.size,
            styled.boxed,
            styled.outline,
            styled.shadow,
            styled.alignment,
            styled.margins
        ),
        ("Tahoma", 24.0, false, 3.0, 1.5, 8, [10.0, 20.0, 30.0])
    );
    assert!(text.spans[0].bold && text.spans[0].italic);
    let ssa = look(&text, 0);
    assert!(!ssa.underline && !ssa.strikeout);

    // ASS's, in each section afresh; the back color is the shadow's
    // alone, and as see-through as it says.
    let script = Script::parse(
        "[V4 Styles]\nFormat: Name, Fontname\nStyle: Other,Tahoma\n\n[V4+ Styles]\n\
         Style: Default,Georgia,30,&H00FFFFFF,&H000000FF,&H00FF0000,&H00000000,0,0,1,1,100,100,\
         0,0,1,2,1,7,5,6,7,1\n",
    );
    let text = line(&script, "Default", [0; 3], "x");
    let styled = text.styled.as_ref().unwrap();
    assert_eq!(
        (&*styled.font, styled.alignment, styled.margins),
        ("Georgia", 7, [5.0, 6.0, 7.0])
    );
    let look = look(&text, 0);
    assert!(look.underline && look.strikeout);
    assert_eq!((look.outline, look.shadow), (0x0000_ffff, 0x0000_00ff));
}

/// A style line's values in ASS's fields, a Default to change.
const VALUES: [&str; 23] = [
    "Default",
    "Arial",
    "20",
    "&H00FFFFFF",
    "&H000000FF",
    "&H00000000",
    "&H80000000",
    "0",
    "0",
    "0",
    "0",
    "100",
    "100",
    "0",
    "0",
    "1",
    "2",
    "2",
    "2",
    "10",
    "10",
    "10",
    "1",
];

/// The Default style `VALUES` define, with `changed` values at their
/// fields.
fn defined(changed: &[(usize, &str)]) -> Style {
    let mut values = VALUES;
    for &(at, value) in changed {
        values[at] = value;
    }
    let values = values.join(",");
    Script::parse(&format!("[V4+ Styles]\n{FORMAT_LINE}\nStyle: {values}")).style("Default")
}

#[test]
fn the_last_style_of_a_name_is_the_one_a_line_or_its_r_names() {
    let script = Script::parse(&format!(
        "[V4+ Styles]\n{FORMAT_LINE}\n\
         Style: Sign,Georgia,30,&H0000FFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,2,2,2,10,10,10,1\n\
         Style: Sign,Verdana,40,&H00FF0000,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,2,2,2,10,10,10,1\n\
         Style: Default,Arial,20,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,2,2,2,10,10,10,1\n\
         Style: Default,Tahoma,22,&H0000FF00,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,2,2,2,10,10,10,1\n\
         Style: DEFAULT,Impact,24,&H0000FF00,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,2,2,2,10,10,10,1\n"
    ));
    for (name, font) in [
        ("Sign", "Verdana"),
        ("Missing", "Tahoma"),
        ("default", "Tahoma"),
        // Whatever else is named so.
        ("DEFAULT", "Tahoma"),
    ] {
        let styled = line(&script, name, [0; 3], "x").styled.unwrap();
        assert_eq!(&*styled.font, font, "{name}");
    }

    // `\r` names a style just as it's written, else it's back to the
    // line's.
    let text = line(
        &script,
        "Default",
        [0; 3],
        r"a{\rSign}b{\rsign}c{\rSign}d{\r*Sign}e",
    );
    let fills: Vec<u32> = text
        .spans
        .iter()
        .map(|span| span.look.unwrap().fill)
        .collect();
    let (green, blue) = (0x00ff_00ff, 0x0000_ffff);
    assert_eq!(fills, [green, blue, green, blue, green]);
}

#[test]
fn a_styles_values_are_read_as_libass_reads_them() {
    // Outlines and shadows no less than 0; sizes and margins as written.
    let style = defined(&[(16, "-3"), (17, "-1"), (2, "-4"), (19, "-5"), (20, "0")]);
    assert_eq!(
        (style.outline, style.shadow, style.size, style.margins),
        (0.0, 0.0, -4.0, [-5.0, 0.0, 10.0])
    );
    assert_eq!(defined(&[(16, "2.5"), (2, "0")]).outline, 2.5);
    assert_eq!(defined(&[(2, "0")]).size, 0.0);

    // Any whole number but 0 is on.
    for (value, on) in [
        ("2", true),
        ("-1", true),
        ("&H1", true),
        ("0", false),
        ("0.5", false),
    ] {
        let style = defined(&[(7, value), (8, value), (9, value), (10, value)]);
        assert_eq!(
            [style.bold, style.italic, style.underline, style.strikeout],
            [on; 4],
            "{value}"
        );
    }
    for (value, boxed) in [
        ("3", true),
        ("4", true),
        ("0x3", true),
        ("2", false),
        ("1", false),
    ] {
        assert_eq!(defined(&[(15, value)]).boxed, boxed, "{value}");
    }

    // Outside 1 to 9, its absolute value's column, above 6 at the top.
    for (value, alignment) in [
        ("1", 1),
        ("3", 3),
        ("4", 4),
        ("6", 6),
        ("7", 7),
        ("9", 9),
        ("0", 2),
        ("10", 7),
        ("11", 8),
        ("12", 9),
        ("13", 7),
        ("-1", 1),
        ("-8", 8),
        ("5.9", 5),
        ("x", 2),
        ("4294967298", 2),
        ("-2147483647", 7),
        ("-2147483648", 2),
    ] {
        assert_eq!(defined(&[(18, value)]).alignment, alignment, "{value}");
    }

    // Colors are whole numbers too: nothing is opaque black.
    for (value, fill) in [
        ("x", 0x0000_00ff),
        ("0x00FF0000", 0x0000_ffff),
        ("255", 0xff00_00ff),
        ("-1", 0xffff_ff00),
    ] {
        assert_eq!(defined(&[(3, value)]).fill, fill, "{value}");
    }

    // A leading `@` is vertical text, the font the rest.
    assert_eq!(&*defined(&[(1, "@MS Gothic")]).font, "MS Gothic");

    // No name is Default's; leading `*`s aren't its.
    assert_eq!(&*defined(&[(0, ""), (1, "Georgia")]).font, "Georgia");
    assert_eq!(
        &*defined(&[(0, "**Default"), (1, "Georgia")]).font,
        "Georgia"
    );
}

#[test]
fn a_whole_number_is_read_as_libass_reads_one() {
    for (value, n) in [
        ("12", 12),
        (" 12px", 12),
        ("-7", -7),
        ("+3", 3),
        ("&HFF", 255),
        ("&hff", 255),
        ("0x10", 16),
        ("0X10", 16),
        ("&H-1", -1),
        ("4294967295", -1),
        ("4294967296", 0),
        ("1e3", 1),
        ("", 0),
        ("abc", 0),
        ("-", 0),
    ] {
        assert_eq!(integer(value), n, "{value}");
    }
}

#[test]
fn sections_are_known_by_how_they_start() {
    let canvas = |header: &str| Script::parse(header).canvas;
    for header in [
        "[script info]\nPlayResX: 640\nPlayResY: 360",
        "[Script Info] ; notes\nPlayResX: 640\nPlayResY: 360",
        // Others aren't sections: what follows is the one before's.
        "[Script Info]\n[Graphics]\nPlayResX: 640\nPlayResY: 360",
        // Byte order marks, and lines that end in carriage returns alone.
        "\u{feff}[Script Info]\rPlayResX: 640\r  \u{feff}PlayResY: 360",
    ] {
        assert_eq!(canvas(header), (640.0, 360.0), "{header:?}");
    }
    // Before any, nothing.
    assert_eq!(canvas("PlayResX: 640\nPlayResY: 360"), (384.0, 288.0));

    let font = |between: &str| {
        let script = Script::parse(&format!(
            "[V4+ Styles]\n{FORMAT_LINE}\n{between}\nStyle: Late,Georgia"
        ));
        script.style("Late").font
    };
    assert_eq!(&*font("[Aegisub Project Garbage]"), "Georgia");
    assert_eq!(&*font("[Events]"), "Arial");
}

#[test]
fn a_headers_wrap_style_is_a_whole_number_of_its_script_info() {
    let wrap = |header: &str| Script::parse(header).wrap;
    assert_eq!(wrap(""), 0);
    assert_eq!(wrap("[Script Info]\nWrapStyle: 2"), 2);
    assert_eq!(wrap("[Script Info]\nwrapstyle:1x"), 1);
    assert_eq!(wrap("[Script Info]\nWrapStyle: 7"), 7);
    assert_eq!(wrap("[V4+ Styles]\nWrapStyle: 2"), 0);
}
