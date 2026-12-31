use super::*;
use crate::ass::testing::{FORMAT_LINE, borders, line, script};
use crate::cue::{BorderStyle, Look, Placement, Text, Turn};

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
            borders(&text),
            styled.border_style
        ),
        ("Arial", 20.0, ([2.0; 2], [1.5; 2]), BorderStyle::Outline)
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
            outline_width: [2.0; 2],
            shadow_offset: [1.5; 2],
            spacing: 0.0,
            turn: Turn::NONE,
            blur: 0.0,
            be: 0,
            size: 20.0,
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
            styled.border_style
        ),
        ("Georgia", 8, [5.0, 6.0, 40.0], BorderStyle::Box)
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
            borders(&text)
        ),
        ("Arial", 18.0, 2, [20.0; 3], ([2.0; 2], [3.0; 2]))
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
            styled.border_style,
            borders(&text),
            styled.alignment,
            styled.margins
        ),
        (
            "Tahoma",
            24.0,
            BorderStyle::Outline,
            ([3.0; 2], [1.5; 2]),
            8,
            [10.0, 20.0, 30.0]
        )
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
fn each_styles_lines_are_counted_till_most_are_placed() {
    let mut script = script();
    let (sign, default) = (script.found("Sign"), script.found("Missing"));
    assert_eq!((sign, default), (Some(1), Some(0)));
    assert!(!script.mostly_placed(sign));
    script.count(sign, true);
    assert!(!script.mostly_placed(sign), "one of two with one more");
    script.count(sign, true);
    assert!(script.mostly_placed(sign), "two of three");
    script.count(sign, false);
    assert!(!script.mostly_placed(sign), "two of four");
    script.count(sign, true);
    assert!(script.mostly_placed(sign), "three of five");
    assert!(!script.mostly_placed(default));

    // libass's style is counted for a script without a Default, apart
    // from its own, and so many lines aren't counted over.
    let mut signs = Script::parse(&format!(
        "[V4+ Styles]\n{FORMAT_LINE}\n\
         Style: Sign,Georgia,30,&H0000FFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,2,2,2,10,10,10,1\n"
    ));
    assert_eq!(signs.found("Missing"), None);
    signs.count(None, true);
    signs.count(None, true);
    assert!(signs.mostly_placed(None));
    assert!(!signs.mostly_placed(signs.found("Sign")));
    let mut bare = Script::parse("");
    assert_eq!(bare.found("Default"), None);
    let most = Tally {
        lines: u32::MAX,
        placed: u32::MAX,
    };
    bare.tally[0] = most;
    bare.count(None, true);
    assert_eq!(bare.tally[0], most);
    assert!(bare.mostly_placed(None));
    let half = 1 << 31;
    bare.tally[0] = Tally {
        lines: half,
        placed: half,
    };
    assert!(bare.mostly_placed(None));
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

    // Scales are percentages and spacing as written, none less than 0.
    let style = defined(&[(11, "150"), (12, "50"), (13, "2.5")]);
    assert_eq!((style.scale, style.spacing), ([1.5, 0.5], 2.5));
    let style = defined(&[(11, "-10"), (12, "0"), (13, "-3")]);
    assert_eq!((style.scale, style.spacing), ([0.0; 2], 0.0));
    // A thousand times at most.
    assert_eq!(
        defined(&[(11, "3e38"), (12, "100000.5")]).scale,
        [1000.0; 2]
    );
    assert_eq!(
        defined(&[(11, "99950"), (12, "1e5")]).scale,
        [999.5, 1000.0]
    );
    // Spacing as far as a point goes.
    let most = i32::MAX as f32;
    assert_eq!(defined(&[(13, "3e38")]).spacing, most);
    assert_eq!(defined(&[(13, "1e9")]).spacing, 1_000_000_000.0);
    assert_eq!(
        (Style::default().scale, Style::default().spacing),
        ([1.0; 2], 0.0)
    );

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
    for (value, border_style) in [
        ("3", BorderStyle::Box),
        ("4", BorderStyle::Back),
        ("0x3", BorderStyle::Box),
        ("2", BorderStyle::Outline),
        ("1", BorderStyle::Outline),
        ("5", BorderStyle::Outline),
        ("-3", BorderStyle::Outline),
    ] {
        assert_eq!(
            defined(&[(15, value)]).border_style,
            border_style,
            "{value}"
        );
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

#[test]
fn a_headers_ycbcr_matrix_is_of_its_script_info_and_carried_to_its_lines() {
    use crate::ycbcr::{Matrix, YCbCr};
    let matrix = |header: &str| Script::parse(header).ycbcr;
    let tv601 = YCbCr {
        matrix: Matrix::Bt601,
        full_range: false,
    };
    assert_eq!(matrix(""), None);
    assert_eq!(matrix("[Script Info]\nYCbCr Matrix: TV.601"), Some(tv601));
    assert_eq!(
        matrix("[Script Info]\nycbcr matrix:pc.709").map(|m| m.full_range),
        Some(true)
    );
    assert_eq!(matrix("[Script Info]\nYCbCr Matrix: None"), None);
    assert_eq!(matrix("[V4+ Styles]\nYCbCr Matrix: TV.601"), None);
    let script = Script::parse("[Script Info]\nYCbCr Matrix: TV.601\n[V4+ Styles]");
    let text = line(&script, "Default", [0; 3], "Hello");
    assert_eq!(text.styled.unwrap().ycbcr, Some(tv601));
}

#[test]
fn outlines_and_shadows_are_in_the_size_the_header_says() {
    let borders = |info: &str| {
        Script::parse(&format!(
            "[Script Info]\nPlayResX: 640\nPlayResY: 360\n{info}\n"
        ))
        .borders
    };
    assert_eq!(borders("ScaledBorderAndShadow: yes"), Some((640.0, 360.0)));
    assert_eq!(borders("ScaledBorderAndShadow: no"), None);
    assert_eq!(borders(""), None, "the video's own pixels without one");
    // LayoutRes, both of them, unless they're scaled.
    let layout = "LayoutResX: 1280\nLayoutResY: 720";
    assert_eq!(borders(layout), Some((1280.0, 720.0)));
    assert_eq!(borders("LayoutResX: 1280"), None);
    assert_eq!(borders("LayoutResY: 720"), None);
    assert_eq!(borders("LayoutResX: 1280\nLayoutResY: 0"), None);
    assert_eq!(borders("LayoutResX: -1\nLayoutResY: 720"), None);
    assert_eq!(
        borders(&format!("{layout}\nScaledBorderAndShadow: yes")),
        Some((640.0, 360.0))
    );
    // In the canvas libass takes without a size.
    assert_eq!(
        Script::parse("[Script Info]\nScaledBorderAndShadow: 1").borders,
        Some((384.0, 288.0))
    );
}

const DEFAULT_LINE: &str = "Style: Default,Arial,20,&H00FFFFFF,&H000000FF,&H00000000,&H80000000,\
                            0,0,0,0,100,100,0,0,1,2,1.5,2,10,12,14,1";
const EVENTS_LINE: &str =
    "Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text";

#[test]
fn scripts_libass_once_scaled_are_scaled_without_a_scaled_border_and_shadow() {
    let borders = |header: &str| Script::parse(header).borders;
    let ass = |info: &str, styles: &str, events: &str| {
        borders(&format!(
            "[Script Info]\nScriptType: v4.00+\n{info}\n\n[V4+ Styles]\n{styles}\n\n\
             [Events]\n{events}\n"
        ))
    };
    let styles = format!("{FORMAT_LINE}\n{DEFAULT_LINE}");
    assert_eq!(ass("", &styles, EVENTS_LINE), None, "the standard formats");
    // A Format line of its own, of styles or events.
    let own = "Format: Name, Fontname, Fontsize\nStyle: Default,Arial,20";
    assert_eq!(ass("", own, EVENTS_LINE), Some(CANVAS));
    assert_eq!(ass("", &styles, "Format: Start, End, Text"), Some(CANVAS));
    assert_eq!(
        ass("ScaledBorderAndShadow: no", own, EVENTS_LINE),
        None,
        "unless it says"
    );
    // SSA's, in an SSA script.
    let ssa_events = EVENTS_LINE.replace("Layer", "Marked");
    let ssa = |styles_format: &str, events: &str| {
        borders(&format!(
            "[Script Info]\nScriptType: v4.00\n\n[V4 Styles]\nFormat: {styles_format}\n\n\
             [Events]\n{events}\n"
        ))
    };
    assert_eq!(ssa(SSA_FORMAT, &ssa_events), None);
    assert_eq!(ssa(FORMAT, &ssa_events), Some(CANVAS));
    assert_eq!(ssa(SSA_FORMAT, EVENTS_LINE), Some(CANVAS));
    // An ASS script's ScriptType says, before its styles' section.
    let events = |info: &str, events: &str| {
        borders(&format!("[Script Info]\n{info}\n\n[Events]\n{events}\n"))
    };
    assert_eq!(events("ScriptType: V4.00+", EVENTS_LINE), None);
    // Without either, SSA's.
    assert_eq!(events("", &ssa_events), None);
    assert_eq!(events("", EVENTS_LINE), Some(CANVAS));
    // Whichever says last, of ScriptTypes read from their ends and styles
    // sections.
    assert_eq!(
        events("ScriptType: v4.00+\nScriptType: 4.00", &ssa_events),
        None
    );
    assert_eq!(
        events("ScriptType: v4.00+\nScriptType: v5", EVENTS_LINE),
        None,
        "not one of them"
    );
    let after = |kind: &str, styles: &str, format: &str, events: &str| {
        borders(&format!(
            "[Script Info]\nScriptType: {kind}\n\n{styles}\nFormat: {format}\n\n\
             [Events]\n{events}\n"
        ))
    };
    assert_eq!(
        after("v4.00+", "[V4 Styles]", SSA_FORMAT, &ssa_events),
        None
    );
    assert_eq!(after("v4.00", "[V4+ Styles]", FORMAT, EVENTS_LINE), None);
}

#[test]
fn scripts_ffmpeg_wrote_from_other_formats_are_scaled() {
    let header = |comment: &str, info: &str, styles: &str| {
        format!(
            "[Script Info]\n{comment}\nScriptType: v4.00+\nPlayResX: 384\nPlayResY: 288\n{info}\n\n\
             [V4+ Styles]\n{FORMAT_LINE}\n{styles}\n\n[Events]\n{EVENTS_LINE}\n"
        )
    };
    let by_ffmpeg = "; Script generated by FFmpeg/Lavc58.134.100";
    let borders = |comment: &str, info: &str, styles: &str| {
        Script::parse(&header(comment, info, styles)).borders
    };
    assert_eq!(borders(by_ffmpeg, "", DEFAULT_LINE), Some(CANVAS));
    // Keys libass doesn't note are as good as none, and those of other
    // sections aren't its script info's.
    assert_eq!(borders(by_ffmpeg, "Title: x", DEFAULT_LINE), Some(CANVAS));
    let events_key =
        header(by_ffmpeg, "", DEFAULT_LINE).replace("[Events]", "[Events]\nWrapStyle: 0");
    assert_eq!(Script::parse(&events_key).borders, Some(CANVAS));
    // Not without its comment, with keys it didn't write, or other styles.
    assert_eq!(
        borders("; Script generated by Aegisub", "", DEFAULT_LINE),
        None
    );
    assert_eq!(borders(by_ffmpeg, "WrapStyle: 0", DEFAULT_LINE), None);
    assert_eq!(
        borders(by_ffmpeg, "ScaledBorderAndShadow: no", DEFAULT_LINE),
        None
    );
    let two = format!(
        "{DEFAULT_LINE}\n{}",
        DEFAULT_LINE.replace("Default", "Sign")
    );
    assert_eq!(borders(by_ffmpeg, "", &two), None);
    let other = DEFAULT_LINE.replace("Default", "Other");
    assert_eq!(borders(by_ffmpeg, "", &other), None);
    // Its comment in its script info only.
    let elsewhere =
        header("", "", DEFAULT_LINE).replace("[Events]", &format!("[Events]\n{by_ffmpeg}"));
    assert_eq!(Script::parse(&elsewhere).borders, None);
    let without = header(by_ffmpeg, "", DEFAULT_LINE).replace("PlayResY: 288\n", "");
    assert_eq!(Script::parse(&without).borders, None, "with all it wrote");
}

#[test]
fn a_headers_yes_is_yes_or_a_whole_number_above_0() {
    for value in [
        "yes",
        "YES",
        "Yes, please",
        "1",
        "+2",
        "007",
        " 3",
        "1.5",
        "2x",
    ] {
        assert!(yes(value), "{value}");
    }
    for value in [
        "no", "", "0", "-1", "+0", "00", "0.5", "x1", "y", "+-1", "-0",
    ] {
        assert!(!yes(value), "{value}");
    }
}

/// `bytes` as a `[Fonts]` section has them, as libass encodes them: each 3
/// bytes 4 letters of 6 bits, plus 33; 1 or 2 bytes over, 2 or 3 letters;
/// in lines of `width`.
fn uuencoded(bytes: &[u8], width: usize) -> String {
    let mut letters = Vec::new();
    for chunk in bytes.chunks(3) {
        let mut value = [0; 3];
        value[..chunk.len()].copy_from_slice(chunk);
        let value = u32::from_be_bytes([0, value[0], value[1], value[2]]);
        for at in 0..=chunk.len() {
            letters.push(((value >> (18 - 6 * at)) & 63) as u8 + 33);
        }
    }
    letters
        .chunks(width)
        .map(|line| String::from_utf8(line.to_vec()).unwrap() + "\n")
        .collect()
}

/// The fonts `header`'s script brings, as they're taken.
fn fonts_of(header: &str) -> Vec<Vec<u8>> {
    let mut script = Script::parse(header);
    let files = script.take_font_files();
    assert_eq!(script.fonts.is_some(), !files.is_empty());
    assert!(script.take_font_files().is_empty(), "kept no longer");
    files
}

#[test]
fn fonts_are_decoded_as_libass_decodes_them() {
    let bytes: Vec<u8> = (0..=255).collect();
    for (length, width) in [(256, 80), (255, 80), (254, 7), (3, 1)] {
        let font = &bytes[..length];
        let header = format!("[Fonts]\nfontname: a.ttf\n{}", uuencoded(font, width));
        assert_eq!(fonts_of(&header), [font], "{length} {width}");
    }
    // Letters past the 6 bits they hold are taken as libass takes them.
    assert_eq!(fonts_of("[Fonts]\nfontname: a\naaa`"), [[0, 0, 0x3f]]);
    // As are spaces after them, though not before.
    assert_eq!(
        fonts_of("[Fonts]\nfontname: a\n  \t!!!!  "),
        [[0, 0, 0, 0xff]]
    );
}

#[test]
fn a_font_runs_from_its_name_to_another_font_or_section() {
    let (a, b) = (uuencoded(b"font a", 80), uuencoded(b"font b", 4));
    let header = format!(
        "[Script Info]\nPlayResX: 640\n[Fonts]\nfontname: a.ttf\n{a}\n\
         fontname: b.ttf\n{b}[Events]\nFormat: Text\n{b}"
    );
    assert_eq!(fonts_of(&header), [b"font a".to_vec(), b"font b".to_vec()]);
    // Lines that start with `[` but no section are the font's.
    let header = "[Fonts]\nfontname: a\n[[[[\n[!!!\n";
    assert_eq!(fonts_of(header), [vec![0xeb, 0xae, 0xba, 0xe8, 0, 0]]);
    let header = "[Fonts]\nfontname: a\n[V4 Stylesheet]!";
    assert_eq!(fonts_of(header)[0].len(), 12);
    // Other sections, in any case, end it.
    let header = "[Fonts]\nfontname: a\n[[[[\n[EVENTS]\n[[[[";
    assert_eq!(fonts_of(header), [vec![0xeb, 0xae, 0xba]]);
    // A section's lines after another without a font's name are none.
    let header = format!("[Fonts]\nfontname: a\n{a}[Events]\n[Fonts]\n{b}");
    assert_eq!(fonts_of(&header), [b"font a".to_vec()]);
    // A line with a name in it, not first, is the font's.
    let fonts = fonts_of("[Fonts]\nfontname: a\n!fontname: b\n!!!!\n");
    assert_eq!(fonts.iter().map(Vec::len).collect::<Vec<_>>(), [12]);
    // Nor is a name not written as libass reads it.
    assert!(fonts_of(&format!("[Fonts]\nFontname: a\n{a}")).is_empty());
    let script = Script::parse(&format!("[Script Info]\nfontname: a\n{a}"));
    assert!(script.fonts.is_none());
}

#[test]
fn fonts_of_no_bytes_or_a_letter_over_are_none() {
    let header = "[Fonts]\nfontname: a\nfontname: b\n!!!!!\nfontname: c\n!!!!!!\n";
    assert_eq!(fonts_of(header), [[0; 4]]);
    assert!(Script::parse("[Fonts]\nfontname: a\n").fonts.is_none());
}

#[test]
fn a_scripts_fonts_come_before_its_files() {
    let file = || Fonts::new(&[b"file".to_vec()], None);
    let header = format!("[Fonts]\nfontname: a\n{}", uuencoded(b"own", 80));
    let brings = |header: &str| {
        let (fonts, files) = file();
        let script = Script::parse(header).with_fonts(fonts.clone());
        let mut script = script.with_font_files(files);
        (script.fonts.clone(), fonts, script.take_font_files())
    };
    let (own, file, files) = brings(&header);
    assert_ne!(own, file, "followed by its file's");
    assert_eq!(files, [b"own".to_vec(), b"file".to_vec()]);
    let (own, file, files) = brings("");
    assert_eq!(own, file);
    assert_eq!(files, [b"file".to_vec()]);
    assert!(Script::parse("").with_fonts(None).fonts.is_none());
}
