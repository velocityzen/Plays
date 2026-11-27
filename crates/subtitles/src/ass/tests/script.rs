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

    // A style is named in any case and with a leading `*`; one it
    // doesn't have is its Default.
    for (name, font, size) in [
        ("sign", "Georgia", 30.0),
        ("*Sign", "Georgia", 30.0),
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

    let script = Script::parse("");
    let text = line(&script, "Default", [0; 3], "x");
    let styled = text.styled.as_ref().unwrap();
    assert_eq!(
        (&*styled.font, styled.size, styled.alignment, styled.margins),
        ("Arial", 18.0, 2, [20.0; 3])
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
             10,10,10,{alpha_level},0\n"
        ));
        let look = look(&line(&script, "Default", [0; 3], "x"), 0);
        (look.fill, look.secondary, look.outline, look.shadow)
    };
    // The fill, its secondary and its outline (the back color) take it;
    // the shadow is half see-through whatever it says.
    assert_eq!(
        look("64"),
        (0xffff_ffbf, 0xffff_00bf, 0x1122_33bf, 0x1122_337f)
    );
    assert_eq!(
        look("0"),
        (0xffff_ffff, 0xffff_00ff, 0x1122_33ff, 0x1122_337f)
    );
    // As far as it goes.
    assert_eq!(look("300").0, 0xffff_ff00);
    assert_eq!(look("-5").0, 0xffff_ffff);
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
