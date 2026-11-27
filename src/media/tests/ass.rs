use super::*;
use crate::media::subtitles::{Clip, Span};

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

/// Each span's text and how it looks.
fn looks(text: &Text) -> Vec<(&str, Span)> {
    let mut at = 0;
    text.spans
        .iter()
        .map(|span| {
            let part = &text.text[at..at + span.len];
            at += span.len;
            (part, *span)
        })
        .collect()
}

fn look(text: &Text, at: usize) -> Look {
    text.spans[at].look.unwrap()
}

#[test]
fn reads_dialogue_lines() {
    let line = Dialogue::parse("12,0,Sign,Actor,0,15,0,,Hello, world");
    assert_eq!(
        line,
        Dialogue {
            style: "Sign",
            margins: [None, Some(15.0), None],
            text: "Hello, world",
        }
    );
    let line = Dialogue::parse("Dialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,Hi, there");
    assert_eq!((line.style, line.text), ("Default", "Hi, there"));
    // Too few fields to be a line: all of it is its text.
    assert_eq!(Dialogue::parse("Just words").text, "Just words");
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
    // Decimal colors, blue-green-red, opaque.
    assert_eq!(
        (look.fill, look.secondary, look.outline),
        (0xff00_00ff, 0xffff_00ff, 0x0000_ffff)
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
fn override_tags_color_and_style_what_follows() {
    let script = script();
    let text = line(
        &script,
        "Default",
        [0; 3],
        r"A{\c&H0000FF&\3c&HFF0000&}B{\1a&H80&\3a&H80&\4a&HFF&}C{\alpha&H00&\c}D{\u1\s1\b1\i1}E{\r}F",
    );
    assert_eq!(text.text, "ABCDEF");
    let fills: Vec<(&str, u32, u32, u32)> = looks(&text)
        .iter()
        .map(|(part, span)| {
            let look = span.look.unwrap();
            (*part, look.fill, look.outline, look.shadow)
        })
        .collect();
    assert_eq!(
        fills,
        [
            ("A", 0xffff_ffff, 0x0000_00ff, 0x0000_007f),
            ("B", 0xff00_00ff, 0x0000_ffff, 0x0000_007f),
            // `\1a`, `\3a` and `\4a` set only the alpha.
            ("C", 0xff00_007f, 0x0000_ff7f, 0x0000_0000),
            // `\c` with no color is the style's, keeping the alpha.
            ("D", 0xffff_ffff, 0x0000_ffff, 0x0000_00ff),
            ("E", 0xffff_ffff, 0x0000_ffff, 0x0000_00ff),
            ("F", 0xffff_ffff, 0x0000_00ff, 0x0000_007f),
        ]
    );
    let e = text.spans[4];
    let e_look = e.look.unwrap();
    assert!(e.bold && e.italic && e_look.underline && e_look.strikeout);
    let f = text.spans[5];
    assert!(!f.bold && !f.italic && !f.look.unwrap().underline, "reset");

    // `\r` with a name is that style; with one the script hasn't, the
    // line's.
    let text = line(
        &script,
        "Default",
        [0; 3],
        r"A{\rSign}B{\c&H00FF00&\rNone}C",
    );
    let fills: Vec<u32> = text.spans.iter().map(|s| s.look.unwrap().fill).collect();
    assert_eq!(fills, [0xffff_ffff, 0xffff_00ff, 0xffff_ffff]);
    assert!(text.spans[1].bold && !text.spans[2].bold);
}

#[test]
fn the_first_place_a_line_is_given_wins() {
    let script = script();
    let placed = |source: &str| {
        let text = line(&script, "Default", [0; 3], source);
        let styled = text.styled.unwrap();
        (styled.alignment, styled.position, text.placement)
    };
    assert_eq!(
        placed(r"{\an7\an3\pos(10,20)\pos(30,40)}x"),
        (7, Some((10.0, 20.0)), Placement::Top)
    );
    assert_eq!(placed(r"{\an4}x{\an9}y"), (4, None, Placement::Middle));
    // A `\move` starts where it starts; `\a` counts SSA's way.
    assert_eq!(
        placed(r"{\move(5,6,100,200,0,500)\a10}x"),
        (5, Some((5.0, 6.0)), Placement::Middle)
    );
    // Out of range, it's the style's, and taken.
    assert_eq!(placed(r"{\an0\an8}x"), (2, None, Placement::Bottom));
    let sign = line(&script, "Sign", [0; 3], r"{\an10\an1}x");
    assert_eq!(sign.styled.unwrap().alignment, 8);
    // As are those SSA has no place for.
    for source in [r"{\a8}x", r"{\a4}x", r"{\a12}x"] {
        assert_eq!(placed(source), (7, None, Placement::Top), "{source}");
    }
    assert_eq!(placed(r"{\pos(1)}x"), (2, None, Placement::Bottom));
}

#[test]
fn a_line_is_sized_by_its_first_letter() {
    let script = script();
    let text = line(
        &script,
        "Default",
        [0; 3],
        r"{\fs10} {\fs30\bord4\shad0\fnHelvetica}Big{\fs5\bord1}small{\fs+2}",
    );
    let styled = text.styled.unwrap();
    assert_eq!(
        (&*styled.font, styled.size, styled.outline, styled.shadow),
        ("Helvetica", 30.0, 4.0, 0.0)
    );
    // Back to the style's with no value, and relative sizes aren't read.
    let text = line(
        &script,
        "Default",
        [0; 3],
        r"{\fs30\fs\bord5\bord\shad5\shad\fn\fs+4}x",
    );
    let styled = text.styled.unwrap();
    assert_eq!(
        (&*styled.font, styled.size, styled.outline, styled.shadow),
        ("Arial", 20.0, 2.0, 1.5)
    );
    // No size is the style's, and outlines and shadows below none none.
    let text = line(&script, "Default", [0; 3], r"{\fs0\bord-3\shad-2}x");
    let styled = text.styled.unwrap();
    assert_eq!(
        (styled.size, styled.outline, styled.shadow),
        (20.0, 0.0, 0.0)
    );
}

#[test]
fn karaoke_syllables_are_sung_in_turn() {
    let script = script();
    let text = line(
        &script,
        "Default",
        [0; 3],
        r"Hey {\k50}Ka{\K100}ra{\ko20}o{\kf40\2c&H00FF00&}ke",
    );
    let sung: Vec<(&str, Option<Karaoke>)> = looks(&text)
        .iter()
        .map(|(part, span)| (*part, span.look.unwrap().karaoke))
        .collect();
    let syllable = |at, outlined| Some(Karaoke { at, outlined });
    assert_eq!(
        sung,
        [
            ("Hey ", None),
            ("Ka", syllable(0, true)),
            // A sweep is sung halfway through.
            ("ra", syllable(1000, true)),
            ("o", syllable(1500, false)),
            ("ke", syllable(1900, true)),
        ]
    );
    assert_eq!(text.spans[4].look.unwrap().secondary, 0x00ff_00ff);
}

#[test]
fn tags_with_parentheses_and_those_not_read_are_passed_over() {
    let script = script();
    let text = line(
        &script,
        "Default",
        [0; 3],
        r"{\org(1,2)\fscx120\frz10\xbord3\blur2\clip(m 0 0 l 5 0 5 5)\fad(1,2,3)}x{\b1}y",
    );
    assert_eq!(text.text, "xy");
    let x = text.spans[0];
    assert!(!x.bold && x.look.unwrap().fill == 0xffff_ffff);
    let styled = text.styled.as_ref().unwrap();
    assert_eq!(styled.outline, 2.0, "\\xbord isn't \\bord");
    assert_eq!(styled.clip, None, "a clip to a shape isn't read");
    assert_eq!(text.timed, None, "nor a fade of three");
    assert!(text.spans[1].bold);
}

/// `text` as a line of `script` in its Default style, as it shows
/// `since` milliseconds into the `duration` it shows for.
fn line_at(script: &Script, text: &str, since: i64, duration: i64) -> Text {
    let start = line(script, "Default", [0; 3], text);
    let timed = start
        .timed
        .as_ref()
        .expect("a line that changes as it shows");
    at(timed, Moment { since, duration }).unwrap()
}

/// Where `text`'s line is `since` milliseconds into the second it shows.
fn position_at(script: &Script, text: &str, since: i64) -> Option<(f32, f32)> {
    line_at(script, text, since, 1000).styled.unwrap().position
}

/// The fill of each span of `text`'s line `since` milliseconds into the
/// second it shows.
fn fills_at(script: &Script, text: &str, since: i64) -> Vec<u32> {
    let text = line_at(script, text, since, 1000);
    text.spans
        .iter()
        .map(|span| span.look.unwrap().fill)
        .collect()
}

#[test]
fn moments_are_whole_milliseconds_into_a_line() {
    assert_eq!(
        Moment::new(1.234_56, Some(5.0)),
        Moment {
            since: 1234,
            duration: 5000
        }
    );
    assert_eq!(Moment::new(-1.0, None), Moment::START);
}

#[test]
fn a_move_goes_from_one_point_to_the_other_as_the_line_shows() {
    let script = script();
    let moving = r"{\move(0,0,100,200,100,300)}x";
    let seen: Vec<_> = [0, 100, 200, 300, 400]
        .map(|since| position_at(&script, moving, since).unwrap())
        .into();
    assert_eq!(
        seen,
        [
            (0.0, 0.0),
            (0.0, 0.0),
            (50.0, 100.0),
            (100.0, 200.0),
            (100.0, 200.0)
        ]
    );
    // Its times either way round.
    let back = r"{\move(0,0,100,200,300,100)}x";
    assert_eq!(position_at(&script, back, 200), Some((50.0, 100.0)));
    // Without times, or with none after the start, all the while it shows.
    for moving in [r"{\move(0,0,100,200)}x", r"{\move(0,0,100,200,0,-5)}x"] {
        assert_eq!(position_at(&script, moving, 250), Some((25.0, 50.0)));
    }
    // A `\pos` before it puts the line in its place.
    let placed = r"{\pos(5,6)\move(0,0,100,200)}x";
    assert_eq!(position_at(&script, placed, 500), Some((5.0, 6.0)));
    // A move of five numbers isn't one, and lines that don't move, fade or
    // change aren't read again.
    for still in [r"{\move(1,2,3,4,5)}x", r"{\pos(1,2)\c&HFF&}x", "x"] {
        assert_eq!(line(&script, "Default", [0; 3], still).timed, None);
    }
}

#[test]
fn fades_fade_the_whole_line_in_and_out_as_it_shows() {
    let script = script();
    let fade = r"x{\fad(100,200)}y";
    let opacities = |since| -> Vec<u32> {
        fills_at(&script, fade, since)
            .into_iter()
            .map(|fill| fill & 0xff)
            .collect()
    };
    // Out of sight at the start, halfway in, in, halfway out and gone at
    // the end, before the fade in the line too.
    for (since, opacity) in [
        (0, 0),
        (50, 128),
        (100, 255),
        (800, 255),
        (900, 128),
        (1000, 0),
    ] {
        assert_eq!(opacities(since), [opacity; 1], "at {since}");
    }
    // Its outlines and shadows too, from how see-through they are.
    let text = line_at(&script, r"{\1a&H80&\fad(100,200)}x", 50, 1000);
    let look = text.spans[0].look.unwrap();
    assert_eq!(
        [look.fill, look.secondary, look.outline, look.shadow],
        [0xffff_ff40, 0xff00_0080, 0x0000_0080, 0x0000_0040]
    );
    // Seven numbers: alphas and the times between them.
    let fade = r"{\fade(255,0,128,0,100,500,600)}x";
    for (since, fill) in [
        (50, 0xffff_ff80),
        (300, 0xffff_ffff),
        (550, 0xffff_ffbf),
        (700, 0xffff_ff7f),
    ] {
        assert_eq!(fills_at(&script, fade, since), [fill], "at {since}");
    }
    // -1 at both ends for the line's own, and at one as it is; alphas
    // past 255 as 255.
    let fade = r"{\fade(255,0,255,-1,100,200,-1)}x";
    assert_eq!(fills_at(&script, fade, 900), [0xffff_ff80]);
    let fade = r"{\fade(255,0,255,-1,100,200,300)}x";
    assert_eq!(fills_at(&script, fade, 250), [0xffff_ff80]);
    let fade = r"{\fade(300,0,0,0,100,200,300)}x";
    assert_eq!(fills_at(&script, fade, 0), [0xffff_ff00]);
    // The first fade is the line's.
    assert_eq!(
        fills_at(&script, r"{\fad(100,0)\fad(0,0)}x", 0),
        [0xffff_ff00]
    );
}

#[test]
fn transitions_change_colors_sizes_and_outlines_as_the_line_shows() {
    let script = script();
    let changing = r"{\t(100,300,\c&H0000FF&\fs40\bord6\shad3.5)}x";
    let at = |since| {
        let text = line_at(&script, changing, since, 1000);
        let styled = text.styled.unwrap();
        let fill = text.spans[0].look.unwrap().fill;
        (fill, styled.size, styled.outline, styled.shadow)
    };
    assert_eq!(at(0), (0xffff_ffff, 20.0, 2.0, 1.5));
    assert_eq!(at(200), (0xff7f_7fff, 30.0, 4.0, 2.5));
    assert_eq!(at(300), (0xff00_00ff, 40.0, 6.0, 3.5));
    // Faster or slower as it says, to the end without times, and from
    // when it says to the end with an end of 0.
    let black = |tags: &str| format!(r"{{\t({tags}\c&H000000&)}}x");
    for (tags, since, fill) in [
        ("0,1000,2,", 500, 0xbfbf_bfff),
        ("2,", 500, 0xbfbf_bfff),
        ("", 500, 0x7f7f_7fff),
        ("500,0,", 750, 0x7f7f_7fff),
        ("500,0,", 400, 0xffff_ffff),
        // No further than all the way.
        ("0,1000,-1,", 500, 0x0000_00ff),
    ] {
        assert_eq!(
            fills_at(&script, &black(tags), since),
            [fill],
            "{tags} {since}"
        );
    }
    // Alphas too, each color's from its own.
    let text = line_at(&script, r"{\t(0,1000,\alpha&HFF&)}x", 500, 1000);
    let look = text.spans[0].look.unwrap();
    assert_eq!(
        [look.fill, look.secondary, look.outline, look.shadow].map(|c| c & 0xff),
        [128, 128, 128, 64]
    );
    // From where the line is then, for what follows it, and in order with
    // the tags around it.
    assert_eq!(
        fills_at(&script, r"x{\t(0,1000,\c&H000000&)}y{\c&H0000FF&}z", 500),
        [0xffff_ffff, 0x7f7f_7fff, 0xff00_00ff]
    );
    assert_eq!(
        fills_at(&script, r"{\c&H0000FF&\t(0,1000,\c&HFF0000&)}x", 500),
        [0x7f00_7fff]
    );
    // What can't change as the line shows is passed over, as is a
    // transition of four numbers.
    let text = line_at(
        &script,
        r"{\t(0,1000,\b1\i1\an8\pos(1,2)\fs+5)}x",
        1000,
        1000,
    );
    let styled = text.styled.as_ref().unwrap();
    assert!(!text.spans[0].bold && !text.spans[0].italic);
    assert_eq!(
        (styled.alignment, styled.position, styled.size),
        (2, None, 20.0)
    );
    let past = line_at(&script, r"{\t(0,1000,-1,\fs40)}x", 500, 1000);
    assert_eq!(past.styled.unwrap().size, 40.0);
    let four = line(&script, "Default", [0; 3], r"{\t(0,1,2,3,\c&H000000&)}x");
    assert_eq!(four.timed, None);
}

#[test]
fn clips_keep_a_line_within_a_rectangle_or_outside_it() {
    let script = script();
    let clip = |text: &str| line(&script, "Default", [0; 3], text).styled.unwrap().clip;
    let within = |rect| {
        Some(Clip {
            rect,
            inverse: false,
        })
    };
    assert_eq!(
        clip(r"{\clip(30,40,10,20)}x"),
        within([10.0, 20.0, 30.0, 40.0])
    );
    assert_eq!(
        clip(r"{\clip(1,2,3,4)}x{\iclip(5,6,7,8)}y"),
        Some(Clip {
            rect: [5.0, 6.0, 7.0, 8.0],
            inverse: true
        }),
        "the last is the line's"
    );
    assert_eq!(clip("x"), None);
    assert_eq!(
        line(&script, "Default", [0; 3], r"{\clip(1,2,3,4)}x").timed,
        None
    );
    // Changing as it shows, from the one before or from the whole canvas.
    let clip_at = |text: &str| line_at(&script, text, 500, 1000).styled.unwrap().clip;
    assert_eq!(
        clip_at(r"{\clip(0,0,100,100)\t(0,1000,\clip(50,50,150,150))}x"),
        within([25.0, 25.0, 125.0, 125.0])
    );
    assert_eq!(
        clip_at(r"{\t(0,1000,\clip(0,0,0,0))}x"),
        within([0.0, 0.0, 320.0, 180.0])
    );
}

#[test]
fn without_a_script_only_words_style_and_placement_are_kept() {
    let text = parse(r"{\c&H0000FF&\an8\pos(1,2)\k10}Hi", None).unwrap();
    assert_eq!(text.styled, None);
    assert_eq!(text.spans[0].look, None);
    assert_eq!(text.placement, Placement::Top);
}

#[test]
fn colors_read_as_ass_writes_them() {
    assert_eq!(parse_color("&H000000FF&"), Some(0xff00_00ff));
    assert_eq!(parse_color("&h80FF0000"), Some(0x0000_ff7f));
    assert_eq!(parse_color("&HFF&"), Some(0xff00_00ff));
    assert_eq!(parse_color("65280"), Some(0x00ff_00ff));
    assert_eq!(parse_color("&Hnope&"), None);
    assert_eq!(parse_color(""), None);
}
