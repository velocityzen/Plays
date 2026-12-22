use std::sync::Arc;

use super::*;
use crate::ass::testing::{FORMAT_LINE, line, script};
use crate::cue::{Align, Clip, ScrollDirection, Span, Wrap};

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
    // With no value, as the line's style has it.
    let text = line(&script, "Sign", [0; 3], r"{\b0\i0}A{\b\i}B");
    let (a, b) = (text.spans[0], text.spans[1]);
    assert!(!a.bold && !a.italic && b.bold && b.italic);
}

#[test]
fn each_color_and_alpha_is_its_own() {
    let script = script();
    let text = line(
        &script,
        "Default",
        [0; 3],
        r"A{\2c&H00FF00&\3c&H00FF00&\4c&H00FF00&}B{\2c\3c\4c}C{\2a&H80&}D{\3a&H40&}E{\4a&HFF&}F{\2a&h80&}G",
    );
    let colors: Vec<(&str, [u32; 4])> = looks(&text)
        .iter()
        .map(|(part, span)| {
            let look = span.look.unwrap();
            (
                *part,
                [look.fill, look.secondary, look.outline, look.shadow],
            )
        })
        .collect();
    let white = 0xffff_ffff;
    assert_eq!(
        colors,
        [
            ("A", [white, 0xff00_00ff, 0x0000_00ff, 0x0000_007f]),
            ("B", [white, 0x00ff_00ff, 0x00ff_00ff, 0x00ff_007f]),
            // With no color, each is back as the style has it.
            ("C", [white, 0xff00_00ff, 0x0000_00ff, 0x0000_007f]),
            ("D", [white, 0xff00_007f, 0x0000_00ff, 0x0000_007f]),
            ("E", [white, 0xff00_007f, 0x0000_00bf, 0x0000_007f]),
            ("F", [white, 0xff00_007f, 0x0000_00bf, 0x0000_0000]),
            // Past a capital `H` only, as libass reads them: `h` is 0.
            ("G", [white, 0xff00_00ff, 0x0000_00bf, 0x0000_0000]),
        ]
    );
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
    // A `\move` starts where it starts, in the third of the canvas it's
    // in; `\a` counts SSA's way.
    assert_eq!(
        placed(r"{\move(5,6,100,200,0,500)\a10}x"),
        (5, Some((5.0, 6.0)), Placement::Top)
    );
    assert_eq!(
        placed(r"{\an8\pos(10,300)}x"),
        (8, Some((10.0, 300.0)), Placement::Bottom)
    );
    // Wherever it's moved to.
    let moving = line(&script, "Default", [0; 3], r"{\move(1,300,1,0)}x");
    let later = at(
        moving.timed.as_ref().unwrap(),
        Moment {
            since: 900,
            duration: 1000,
        },
    )
    .unwrap();
    let (_, y) = later.styled.unwrap().position.unwrap();
    assert!((y - 30.0).abs() < 0.01, "at {y}");
    assert_eq!(later.placement, Placement::Bottom);
    // Out of range, it's the style's, and taken.
    assert_eq!(placed(r"{\an0\an8}x"), (2, None, Placement::Bottom));
    let sign = line(&script, "Sign", [0; 3], r"{\an10\an1}x");
    assert_eq!(sign.styled.unwrap().alignment, 8);
    let sign = line(&script, "Sign", [0; 3], r"{\a0\an1}x");
    assert_eq!(sign.styled.unwrap().alignment, 8);
    // Those SSA has no place for as VSFilter takes them, and those past
    // its places as the style has it, taken too.
    for source in [r"{\a8}x", r"{\a4}x"] {
        assert_eq!(placed(source), (7, None, Placement::Top), "{source}");
    }
    for source in [r"{\a12\an8}x", r"{\a0}x", r"{\a16}x", r"{\a-1}x", r"{\a}x"] {
        assert_eq!(placed(source), (2, None, Placement::Bottom), "{source}");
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
        ("Helvetica", 30.0, [4.0; 2], [0.0; 2])
    );
    // Back to the style's with no value.
    let text = line(
        &script,
        "Default",
        [0; 3],
        r"{\fs30\fs\bord5\bord\shad5\shad\fnTimes\fn}x",
    );
    let styled = text.styled.unwrap();
    assert_eq!(
        (&*styled.font, styled.size, styled.outline, styled.shadow),
        ("Arial", 20.0, [2.0; 2], [1.5; 2])
    );
    // `\fs+n` and `\fs-n` by `n` tenths more or less; `\fsc` is the
    // scales'.
    for (tags, size) in [
        (r"\fs+5", 30.0),
        (r"\fs-5", 10.0),
        (r"\fs30\fs-5", 15.0),
        (r"\fs-10", 20.0),
        (r"\fs30\fsc", 30.0),
    ] {
        let text = line(&script, "Default", [0; 3], &format!("{{{tags}}}x"));
        assert_eq!(text.styled.unwrap().size, size, "{tags}");
    }
    // No size is the style's, and outlines and shadows below none none.
    let text = line(&script, "Default", [0; 3], r"{\fs0\bord-3\shad-2}x");
    let styled = text.styled.unwrap();
    assert_eq!(
        (styled.size, styled.outline, styled.shadow),
        (20.0, [0.0; 2], [0.0; 2])
    );
}

#[test]
fn letters_are_spaced_and_scaled_as_libass_spaces_and_scales_them() {
    let script = script();
    let spacings = |text: &Text| -> Vec<f32> {
        text.spans
            .iter()
            .map(|span| span.look.unwrap().spacing)
            .collect()
    };
    // `\fsp` sets apart what follows, times `\fscx`, closer for less than
    // none, and back as the style has it with none; each a run of its own.
    let text = line(
        &script,
        "Default",
        [0; 3],
        r"a{\fsp2}b{\fscx50}c{\fsp-1}d{\fsp}e{\fsp3\fscx}f",
    );
    assert_eq!(spacings(&text), [0.0, 2.0, 1.0, -0.5, 0.0, 3.0]);
    // A style's Spacing, times its ScaleX.
    let spaced = Script::parse(&format!(
        "[V4+ Styles]\n{FORMAT_LINE}\n\
         Style: Default,Arial,20,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,200,100,1.5,0,1,2,2,2,10,10,10,1\n"
    ));
    let text = line(
        &spaced,
        "Default",
        [0; 3],
        r"a{\fscx100}b{\fscx}c{\fsp5\fsp}d",
    );
    assert_eq!(spacings(&text), [3.0, 1.5, 3.0]);
    // The first letter's `\fscy` sizes the line, unless it's none and so
    // the letter isn't drawn; its `\fscx` only stretches it.
    for (tags, size, scale) in [
        (r"\fscx200\fscy200", 40.0, 2.0),
        (r"\fscy0", 20.0, 1.0),
        (r"\fscx50\fscy50", 10.0, 0.5),
        (r"\fscy50\fscx50", 10.0, 0.5),
        (r"\fscx200", 20.0, 1.0),
        (r"\fscy200", 40.0, 2.0),
        (r"\fscx200\fscy200\fsc", 20.0, 1.0),
        (r"\fscx200\fscy200\fscx\fscy", 20.0, 1.0),
    ] {
        let styled = line(&script, "Default", [0; 3], &format!("{{{tags}}}x"))
            .styled
            .unwrap();
        assert_eq!((styled.size, styled.scale), (size, scale), "{tags}");
    }
    let styled = line(&script, "Default", [0; 3], r"x{\fscx200\fscy200}y")
        .styled
        .unwrap();
    assert_eq!((styled.size, styled.scale), (20.0, 1.0));
    // A scale of none, or less, isn't drawn; `\fsc` draws it again.
    for tags in [r"\fscx0\fsc", r"\fscy0\fsc"] {
        let text = line(&script, "Default", [0; 3], &format!("{{{tags}}}x"));
        assert_eq!(look_of(&text, 0).fill & 0xff, 255, "{tags}");
    }
    for tags in [r"\fscx0", r"\fscy-5"] {
        let text = line(&script, "Default", [0; 3], &format!("x{{{tags}}}y"));
        let alphas = |at: usize| {
            let look = look_of(&text, at);
            [look.fill, look.secondary, look.outline, look.shadow].map(|c| c & 0xff)
        };
        assert_eq!(alphas(0), [255, 255, 255, 127], "{tags}");
        assert_eq!(alphas(1), [0; 4], "{tags}");
    }
    // Both change as the line shows.
    let text = line_at(&script, r"{\t(0,1000,\fscx300\fscy300\fsp4)}x", 500, 1000);
    assert_eq!(spacings(&text), [4.0]);
    assert_eq!(text.styled.unwrap().size, 40.0);
    let text = line_at(&script, r"{\fscx300\t(0,1000,\fscx-100)}x", 500, 1000);
    assert_eq!(text.styled.unwrap().scale, 1.0);
    let text = line_at(&script, r"{\fsp4\fscx300\t(0,1000,\fscx-300)}x", 500, 1000);
    assert_eq!(spacings(&text), [0.0]);
}

#[test]
fn letters_are_turned_slanted_and_stretched_as_libass_turns_them() {
    let script = script();
    let turns = |text: &Text| -> Vec<Turn> {
        text.spans
            .iter()
            .map(|span| span.look.unwrap().turn)
            .collect()
    };
    let turn = |angles, slant, stretch| Turn {
        angles,
        slant,
        stretch,
    };
    // Each axis on its own, `\fr` as `\frz`, and the style's without a
    // value.
    let text = line(
        &script,
        "Default",
        [0; 3],
        r"a{\frx10\fry20\frz30}b{\fr40\fax0.5\fay-0.25}c{\frx\fry\frz\fax\fay}d",
    );
    assert_eq!(text.text, "abcd");
    assert_eq!(
        turns(&text),
        [
            Turn::NONE,
            turn([10.0, 20.0, 30.0], [0.0; 2], 1.0),
            turn([10.0, 20.0, 40.0], [0.5, -0.25], 1.0),
            Turn::NONE,
        ]
    );
    // A style's Angle turns it about z, as `\r` turns it back; its scales
    // stretch it, as `\fscx` over `\fscy` does, or alone where that's none,
    // and a thousand times at most.
    let angled = Script::parse(&format!(
        "[V4+ Styles]\n{FORMAT_LINE}\n\
         Style: Default,Arial,20,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,200,100,0,15,1,2,2,2,10,10,10,1\n"
    ));
    let text = line(
        &angled,
        "Default",
        [0; 3],
        r"a{\frz5\fscx50}b{\r}c{\fscy0}d{\fscy0.01\fscx100}e{\fscy100\fscx0.01}f{\fscx0}g",
    );
    let z = |angle| [0.0, 0.0, angle];
    assert_eq!(
        turns(&text),
        [
            turn(z(15.0), [0.0; 2], 2.0),
            turn(z(5.0), [0.0; 2], 0.5),
            turn(z(15.0), [0.0; 2], 2.0),
            turn(z(15.0), [0.0; 2], 2.0),
            turn(z(15.0), [0.0; 2], 1000.0),
            turn(z(15.0), [0.0; 2], 0.001),
            turn(z(15.0), [0.0; 2], 0.001),
        ]
    );
    // `\frz` without a value turns it back to its style's Angle.
    let text = line(&angled, "Default", [0; 3], r"{\frz5\frz}x");
    assert_eq!(turns(&text), [turn(z(15.0), [0.0; 2], 2.0)]);
    // Toward where a transition goes as the line shows, each axis, slant
    // and stretch, at its accel.
    let changing = r"{\t(0,1000,\frx30\fry-40\frz90\fax1\fay0.5\fscx300)}x";
    let text = line_at(&script, changing, 500, 1000);
    assert_eq!(turns(&text), [turn([15.0, -20.0, 45.0], [0.5, 0.25], 2.0)]);
    let text = line_at(&script, r"{\t(0,1000,2,\frx40\fay1\fscx500)}x", 500, 1000);
    assert_eq!(turns(&text), [turn([10.0, 0.0, 0.0], [0.0, 0.25], 2.0)]);
    // A line's turned about its first `\org`, which keeps it from
    // colliding; about its alignment's point without one.
    let text = line(&script, "Default", [0; 3], r"{\org(10,20)}x{\org(30,40)}y");
    let styled = text.styled.unwrap();
    assert_eq!(styled.origin, Some((10.0, 20.0)));
    assert!(!styled.collides);
    let text = line(&script, "Default", [0; 3], r"{\org(10)\frz10}x");
    let styled = text.styled.unwrap();
    assert_eq!(styled.origin, None);
    assert!(styled.collides);
}

fn look_of(text: &Text, at: usize) -> Look {
    text.spans[at].look.unwrap()
}

/// When a part of a line is sung, for how long and how.
type Timed = Option<(i32, i32, KaraokeEffect)>;

/// Each span of `text`, a line of the script's, and when it's sung.
fn sung(text: &str) -> Vec<(String, Timed)> {
    let text = line(&script(), "Default", [0; 3], text);
    looks(&text)
        .iter()
        .map(|(part, span)| {
            let karaoke = span.look.unwrap().syllable();
            let timed = karaoke.map(|karaoke| (karaoke.at, karaoke.length, karaoke.effect));
            ((*part).to_owned(), timed)
        })
        .collect()
}

/// `runs` as `sung` has them.
fn named(runs: &[(&str, Timed)]) -> Vec<(String, Timed)> {
    runs.iter()
        .map(|(part, timed)| ((*part).to_owned(), *timed))
        .collect()
}

#[test]
fn a_drawing_and_what_follows_it_are_sung_as_their_syllable_ends() {
    let sweep = KaraokeEffect::Sweep;
    let drawn = |after: &str| format!("{DRAWN}{after}");
    // Last, it is; first, the letters after it are.
    assert_eq!(
        sung(r"{\kf100}ab{\p1}m 0 0 l 9 9{\p0}c{\kf50}d"),
        named(&[
            ("ab", Some((0, 1000, sweep))),
            (&drawn("c"), Some((1000, 0, sweep))),
            ("d", Some((1000, 500, sweep))),
        ])
    );
    assert_eq!(
        sung(r"{\kf100\p1}m 0 0 l 9 9{\p0}ab{\kf50}c"),
        named(&[
            (&drawn(""), Some((0, 1000, sweep))),
            ("ab", Some((1000, 0, sweep))),
            ("c", Some((1000, 500, sweep))),
        ])
    );
    // Before any syllable, neither is sung at all.
    assert_eq!(
        sung(r"{\p1}m 0 0 l 9 9{\p0}a{\kf100}b"),
        named(&[(&drawn("a"), None), ("b", Some((0, 1000, sweep)))])
    );
}

#[test]
fn karaoke_syllables_are_sung_in_turn() {
    let script = script();
    let (switch, sweep, outline) = (
        KaraokeEffect::Switch,
        KaraokeEffect::Sweep,
        KaraokeEffect::Outline,
    );
    // Each after the one before, for as long as it says.
    assert_eq!(
        sung(r"Hey {\k50}Ka{\K100}ra{\ko20}o{\kf40\2c&H00FF00&}ke"),
        named(&[
            ("Hey ", None),
            ("Ka", Some((0, 500, switch))),
            ("ra", Some((500, 1000, sweep))),
            ("o", Some((1500, 200, outline))),
            ("ke", Some((1700, 400, sweep))),
        ])
    );
    let text = line(&script, "Default", [0; 3], r"{\kf40\2c&H00FF00&}ke");
    assert_eq!(text.spans[0].look.unwrap().secondary, 0x00ff_00ff);
    // A second without a length; `\kt` sets when the next starts, from
    // the line's, and alone doesn't start one: "e" is "d"'s.
    assert_eq!(
        sung(r"{\k}a{\kf}b{\kt50\k20}c{\ko(10)}d{\kt}e{\k5}f{\k5}g"),
        named(&[
            ("a", Some((0, 1000, switch))),
            ("b", Some((1000, 1000, sweep))),
            ("c", Some((500, 200, switch))),
            ("de", Some((700, 100, outline))),
            ("f", Some((0, 50, switch))),
            ("g", Some((50, 50, switch))),
        ])
    );
    // Two with nothing between, the second after the first; `\kt` after
    // one, the line's own time.
    assert_eq!(
        sung(r"{\k10\k20}a"),
        named(&[("a", Some((100, 200, switch)))])
    );
    assert_eq!(
        sung(r"{\k50\kt10}a{\k10}b"),
        named(&[
            ("a", Some((100, 0, switch))),
            ("b", Some((100, 100, switch))),
        ])
    );
    // A length less than none goes back; one past an `i32` is the least
    // there is; hundredths are cut to milliseconds.
    assert_eq!(
        sung(r"{\k100}a{\k-50}b{\k10}c{\k1.55}d{\k2.3}e"),
        named(&[
            ("a", Some((0, 1000, switch))),
            ("b", Some((1000, -500, switch))),
            ("c", Some((500, 100, switch))),
            ("d", Some((600, 15, switch))),
            ("e", Some((615, 23, switch))),
        ])
    );
    assert_eq!(sung(r"{\k1e9}a")[0].1, Some((0, i32::MIN, switch)));
    assert_eq!(sung(r"{\k214748364.75}a")[0].1, Some((0, i32::MAX, switch)));
    // What a change of style starts is sung as its syllable ends.
    assert_eq!(
        sung(r"{\k100}a{\b1}b{\kf100}c{\i1}d"),
        named(&[
            ("a", Some((0, 1000, switch))),
            ("b", Some((1000, 0, switch))),
            ("c", Some((1000, 1000, sweep))),
            ("d", Some((2000, 0, sweep))),
        ])
    );
    // A syllable of no length goes on with the one before, unless it's
    // sung another way.
    assert_eq!(
        sung(r"{\k100}a{\k0}b{\kf0}c"),
        named(&[
            ("ab", Some((0, 1000, switch))),
            ("c", Some((1000, 0, sweep))),
        ])
    );
    // The lengths of those before it still count towards the next.
    assert_eq!(
        sung(r"{\k50}x{\k100\k0}ab{\k10}c{\k10}d"),
        named(&[
            ("xab", Some((0, 500, switch))),
            ("c", Some((1500, 100, switch))),
            ("d", Some((1600, 100, switch))),
        ])
    );
    // So does the first letter of each line, after spaces.
    assert_eq!(
        sung(r"{\k50} a\N{\k50}b\Nc"),
        named(&[
            ("a", Some((500, 0, switch))),
            ("\nb", Some((500, 500, switch))),
            ("\nc", Some((1000, 0, switch))),
        ])
    );
}

#[test]
fn karaoke_lengths_adding_up_past_an_i32_wrap_as_libass_times_do() {
    let script = script();
    let source = r"{\k200000000}a{\k200000000}b{\k200000000}c";
    let text = line(&script, "Default", [0; 3], source);
    let sung: Vec<(&str, Timed)> = looks(&text)
        .into_iter()
        .map(|(part, span)| {
            let karaoke = span.look.unwrap().syllable();
            (
                part,
                karaoke.map(|karaoke| (karaoke.at, karaoke.length, karaoke.effect)),
            )
        })
        .collect();
    let switch = KaraokeEffect::Switch;
    assert_eq!(
        sung,
        [
            ("a", Some((0, 2_000_000_000, switch))),
            ("b", Some((2_000_000_000, 2_000_000_000, switch))),
            ("c", Some((-294_967_296, 2_000_000_000, switch))),
        ]
    );
}

#[test]
fn outlines_and_shadows_are_set_across_and_down_on_their_own() {
    let script = script();
    // The Default style's are 2 wide and 1.5 out.
    let borders = |tags: &str| {
        let text = line(&script, "Default", [0; 3], &format!("{{{tags}}}x"));
        let styled = text.styled.unwrap();
        (styled.outline, styled.shadow)
    };
    assert_eq!(borders(r"\xbord3"), ([3.0, 2.0], [1.5; 2]));
    assert_eq!(borders(r"\ybord4"), ([2.0, 4.0], [1.5; 2]));
    assert_eq!(borders(r"\bord5\xbord1"), ([1.0, 5.0], [1.5; 2]));
    assert_eq!(borders(r"\xbord1\bord5"), ([5.0; 2], [1.5; 2]));
    assert_eq!(borders(r"\xshad3\yshad4"), ([2.0; 2], [3.0, 4.0]));
    // Shadows may go left and up, but not `\shad`'s, and outlines are no
    // less than none.
    assert_eq!(borders(r"\xshad-3\yshad-4"), ([2.0; 2], [-3.0, -4.0]));
    assert_eq!(borders(r"\shad-3"), ([2.0; 2], [0.0; 2]));
    assert_eq!(borders(r"\xbord-3\ybord-1"), ([0.0; 2], [1.5; 2]));
    // Without a value, the style's.
    assert_eq!(borders(r"\bord5\xbord"), ([2.0, 5.0], [1.5; 2]));
    assert_eq!(borders(r"\shad5\yshad"), ([2.0; 2], [5.0, 1.5]));
    assert_eq!(borders(r"\xshad5\shad"), ([2.0; 2], [1.5; 2]));
    // Each from where it is, as a transition goes; `\shad`'s no less than
    // none once there.
    let at = |tags: &str| {
        let text = line_at(&script, &format!("{{{tags}}}x"), 50, 1000);
        let styled = text.styled.unwrap();
        (styled.outline, styled.shadow)
    };
    assert_eq!(
        at(r"\t(0,100,\xbord6\yshad-4.5)"),
        ([4.0, 2.0], [1.5, -1.5])
    );
    assert_eq!(at(r"\ybord4\t(0,100,\ybord0)"), ([2.0; 2], [1.5; 2]));
    assert_eq!(at(r"\t(0,100,\shad-4)"), ([2.0; 2], [0.0; 2]));
    assert_eq!(at(r"\xshad-4\t(0,100,\shad0)"), ([2.0; 2], [0.0, 0.75]));
}

#[test]
fn blurs_are_read_as_libass_reads_them() {
    let script = script();
    let blurs = |text: &Text| -> Vec<(f32, u8)> {
        text.spans
            .iter()
            .map(|span| span.look.unwrap())
            .map(|look| (look.blur, look.be))
            .collect()
    };
    let blur = |tags: &str| blurs(&line(&script, "Default", [0; 3], &format!("{{{tags}}}x")))[0];
    assert_eq!(blur(""), (0.0, 0));
    assert_eq!(blur(r"\blur2.5\be3"), (2.5, 3));
    // 100 and 127 at most, none at least, and none without a value or
    // back to the style.
    assert_eq!(blur(r"\blur200\be200"), (100.0, 127));
    assert_eq!(blur(r"\blur-2\be-2"), (0.0, 0));
    assert_eq!(blur(r"\blur3\be2\blur\be"), (0.0, 0));
    assert_eq!(blur(r"\blur3\be2\r"), (0.0, 0));
    // `\be` a half more, then its fraction dropped, as VSFilter has it.
    assert_eq!(blur(r"\be1.5"), (0.0, 2));
    assert_eq!(blur(r"\be1.4"), (0.0, 1));
    assert_eq!(blur(r"\be-1.4"), (0.0, 0));
    // Each run its own.
    let text = line(&script, "Default", [0; 3], r"{\blur1}a{\be2}b");
    assert_eq!(blurs(&text), [(1.0, 0), (1.0, 2)]);
    // Toward where a transition goes, `\be` rounded there.
    let text = line_at(&script, r"{\blur2\be1\t(0,100,\blur6\be4)}x", 50, 1000);
    assert_eq!(blurs(&text), [(4.0, 3)]);
    let text = line_at(&script, r"{\be1\t(0,100,\be2)}x", 40, 1000);
    assert_eq!(blurs(&text), [(0.0, 1)]);
    // In the script's LayoutRes, if it has both; else the video's pixels.
    let laid = |info: &str| {
        let script = Script::parse(&format!("[Script Info]\n{info}\n"));
        line(&script, "Default", [0; 3], "x").styled.unwrap().blurs
    };
    let layout = "LayoutResX: 1280\nLayoutResY: 720";
    assert_eq!(laid(layout), Some((1280.0, 720.0)));
    assert_eq!(
        laid(&format!("{layout}\nScaledBorderAndShadow: yes")),
        Some((1280.0, 720.0))
    );
    assert_eq!(laid("LayoutResX: 1280"), None);
}

#[test]
fn each_run_has_its_own_outline_and_shadow() {
    let script = script();
    let text = line(&script, "Default", [0; 3], r"a{\bord5\xshad-2}b{\ybord1}c");
    let widths: Vec<_> = text
        .spans
        .iter()
        .map(|span| {
            let look = span.look.unwrap();
            (look.outline_width, look.shadow_offset)
        })
        .collect();
    assert_eq!(
        widths,
        [
            ([2.0; 2], [1.5; 2]),
            ([5.0; 2], [-2.0, 1.5]),
            ([5.0, 1.0], [-2.0, 1.5])
        ]
    );
    // The line's are its first letter's.
    let styled = text.styled.unwrap();
    assert_eq!((styled.outline, styled.shadow), ([2.0; 2], [1.5; 2]));
}

#[test]
fn tags_with_parentheses_and_those_not_read_are_passed_over() {
    let script = script();
    let text = line(
        &script,
        "Default",
        [0; 3],
        r"{\org(1,2)\fscx120\frz10\be3\blur2\clip(m 0 0 l 5 0 5 5)\fad(1,2,3)}x{\b1}y",
    );
    assert_eq!(text.text, "xy");
    let x = text.spans[0];
    assert!(!x.bold && x.look.unwrap().fill == 0xffff_ffff);
    let styled = text.styled.as_ref().unwrap();
    assert_eq!(styled.outline, [2.0; 2], "\\be isn't \\bord");
    assert_eq!(styled.clip, None, "a clip to a drawing isn't a rectangle");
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
    // A `\pos` before it puts the line in its place, where it stays.
    let placed = line(
        &script,
        "Default",
        [0; 3],
        r"{\pos(5,6)\move(0,0,100,200)}x",
    );
    assert_eq!(placed.styled.unwrap().position, Some((5.0, 6.0)));
    assert_eq!(placed.timed, None);
    // A move of five numbers isn't one, and lines that don't move, fade or
    // change aren't read again.
    for still in [r"{\move(1,2,3,4,5)}x", r"{\pos(1,2)\c&HFF&}x", "x"] {
        assert_eq!(line(&script, "Default", [0; 3], still).timed, None);
    }
}

#[test]
fn a_point_is_read_no_further_than_an_i32_goes() {
    let script = script();
    let styled = |source| line(&script, "Default", [0; 3], source).styled.unwrap();
    let (most, least) = (i32::MAX as f32, i32::MIN as f32);
    assert_eq!(styled(r"{\pos(3e38,-1e39)}x").position, Some((most, least)));
    assert_eq!(styled(r"{\org(-3e38,5)}x").origin, Some((least, 5.0)));
    assert_eq!(styled(r"{\pos(2.5,-7e3)}x").position, Some((2.5, -7000.0)));
    let moving = r"{\move(3e38,0,0,-3e38)}x";
    assert_eq!(position_at(&script, moving, 0), Some((most, 0.0)));
    assert_eq!(position_at(&script, moving, 1000), Some((0.0, least)));
}

#[test]
fn a_slant_is_a_thousand_at_most_either_way() {
    let script = script();
    let text = line(
        &script,
        "Default",
        [0; 3],
        r"a{\fax3e38\fay-1e4}b{\fax-2e3\fay999.5}c",
    );
    let slants: Vec<[f32; 2]> = text
        .spans
        .iter()
        .map(|span| span.look.unwrap().turn.slant)
        .collect();
    assert_eq!(slants, [[0.0; 2], [1000.0, -1000.0], [-1000.0, 999.5]]);
}

#[test]
fn a_scale_is_a_thousand_times_at_most() {
    let script = script();
    let styled = |source| line(&script, "Default", [0; 3], source).styled.unwrap();
    // `\fscy` sizes the line, as far as a thousand times.
    let tall = styled(r"{\fscy3e38}x");
    assert_eq!((tall.size, tall.scale), (20_000.0, 1000.0));
    assert_eq!(styled(r"{\fscy100000.5}x").scale, 1000.0);
    assert_eq!(styled(r"{\fscy99950}x").scale, 999.5);
    // `\fscx` sets letters apart a thousand times at most, and with
    // `\fscy` stretches them as much as both are scaled.
    let text = line(
        &script,
        "Default",
        [0; 3],
        r"{\fsp2\fscx3e38}a{\fscy1e6}b{\fscx99950\fscy99950}c",
    );
    let looks: Vec<Look> = (0..3).map(|at| look_of(&text, at)).collect();
    let spacings: Vec<f32> = looks.iter().map(|look| look.spacing).collect();
    assert_eq!(spacings, [2000.0, 2000.0, 1999.0]);
    let stretches: Vec<f32> = looks.iter().map(|look| look.turn.stretch).collect();
    assert_eq!(stretches, [1000.0, 1.0, 1.0]);
    // Changing from past a thousand, it changes from a thousand.
    let text = line_at(&script, r"{\fscy3e38\t(0,1000,\fscy100)}x", 500, 1000);
    assert_eq!(text.styled.unwrap().scale, 500.5);
}

#[test]
fn a_spacing_is_read_as_far_as_a_point_goes() {
    let script = script();
    let (most, least) = (i32::MAX as f32, i32::MIN as f32);
    let text = line(
        &script,
        "Default",
        [0; 3],
        r"{\fsp3e38}a{\fsp-1e39}b{\fsp7.5}c{\fscx200\fsp3e38}d",
    );
    let spacings: Vec<f32> = (0..4).map(|at| look_of(&text, at).spacing).collect();
    assert_eq!(spacings, [most, least, 7.5, most * 2.0]);
    // Changing from further, it changes from as far as a point goes.
    let text = line_at(&script, r"{\fsp3e38\t(0,1000,\fsp0)}x", 500, 1000);
    assert_eq!(look_of(&text, 0).spacing, most / 2.0);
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
    // However little.
    let text = line(&script, "Default", [0; 3], r"{\fade(1,1,1,0,0,0,0)}x");
    assert_eq!(text.spans[0].look.unwrap().fill, 0xffff_fffe);
    // Faded all the way, looks once apart are one.
    let text = line_at(&script, r"{\fad(100,0)}a{\1a&H80&}b\Nc", 0, 1000);
    let parts: Vec<_> = looks(&text).into_iter().map(|(part, _)| part).collect();
    assert_eq!(parts, ["ab\nc"]);
}

#[test]
fn times_far_past_a_line_are_as_far_as_it_goes() {
    let script = script();
    assert_eq!(
        fills_at(&script, r"{\t(-99999999999,0,\c&H000000&)}x", 500),
        [0x0000_00ff]
    );
    let far = r"{\move(0,0,100,0,-99999999999,99999999999)}x";
    let (x, _) = position_at(&script, far, 500).unwrap();
    assert!((x - 50.0).abs() < 0.01, "{x}");
    for fade in [
        r"{\fade(255,0,255,-1,0,-99999999999,-1)}x",
        r"{\fad(-99999999999,-99999999999)}x",
    ] {
        assert_eq!(fills_at(&script, fade, 500), [0xffff_ffff], "{fade}");
    }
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
    assert_eq!(at(0), (0xffff_ffff, 20.0, [2.0; 2], [1.5; 2]));
    assert_eq!(at(200), (0xff7f_7fff, 30.0, [4.0; 2], [2.5; 2]));
    assert_eq!(at(300), (0xff00_00ff, 40.0, [6.0; 2], [3.5; 2]));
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
    // What can't change as the line shows takes effect at once, and a
    // transition of only that doesn't change the line, as one of four
    // numbers doesn't.
    let text = line(
        &script,
        "Default",
        [0; 3],
        r"{\t(0,1000,\b1\i1\an8\pos(1,2))}x",
    );
    let styled = text.styled.as_ref().unwrap();
    assert!(text.spans[0].bold && text.spans[0].italic);
    assert_eq!(
        (styled.alignment, styled.position, styled.size),
        (8, Some((1.0, 2.0)), 20.0)
    );
    assert_eq!(text.timed, None);
    // In turn with what does change: a `\r` within resets what's before it.
    let text = line_at(&script, r"{\t(0,1000,\c&H000000&\r\fs+10\u1)}x", 500, 1000);
    let span = text.spans[0];
    assert_eq!(span.look.unwrap().fill, 0xffff_ffff);
    assert!(span.look.unwrap().underline);
    assert_eq!(text.styled.unwrap().size, 30.0);
    // A `\t` within one isn't read.
    let nested = line(&script, "Default", [0; 3], r"{\t(\t(\c&H000000&))}x");
    assert_eq!(nested.timed, None);
    let past = line_at(&script, r"{\t(0,1000,-1,\fs40)}x", 500, 1000);
    assert_eq!(past.styled.unwrap().size, 40.0);
    let four = line(&script, "Default", [0; 3], r"{\t(0,1,2,3,\c&H000000&)}x");
    assert_eq!(four.timed, None);
}

#[test]
fn a_vector_clip_is_the_first_drawing_a_line_is_clipped_to() {
    let script = script();
    let shape = |text: &str| {
        line(&script, "Default", [0; 3], text)
            .styled
            .unwrap()
            .shape_clip
    };
    let clip = |source: &str, scale: i32, inverse: bool| {
        Some(ShapeClip {
            drawing: Arc::new(Drawing::parse(source, scale)),
            inverse,
        })
    };
    let square = "m 0 0 l 8 0 8 8 0 8";
    assert_eq!(
        shape(r"{\clip(m 0 0 l 8 0 8 8 0 8)}x"),
        clip(square, 1, false)
    );
    assert_eq!(
        shape(r"{\iclip(2,m 0 0 l 8 0 8 8 0 8)}x"),
        clip(square, 2, true)
    );
    // Its scale a whole number, as libass reads one.
    assert_eq!(
        shape(r"{\clip(3.9,m 0 0 l 8 0 8 8 0 8)}x"),
        clip(square, 3, false)
    );
    assert_eq!(
        shape(r"{\clip(1e2,m 0 0 l 8 0 8 8 0 8)}x"),
        clip(square, 1, false)
    );
    // The first, wherever it is, and within a `\t` as well.
    assert_eq!(
        shape(r"{\clip(m 0 0 l 8 0 8 8 0 8)}x{\iclip(m 0 0 l 5 0 5 5)}y"),
        clip(square, 1, false)
    );
    assert_eq!(
        shape(r"{\t(0,100,\iclip(m 0 0 l 8 0 8 8 0 8))\clip(m 1 1 l 2 2)}x"),
        clip(square, 1, true)
    );
    // Along with a rectangle, which it doesn't take the place of.
    let both = line(
        &script,
        "Default",
        [0; 3],
        r"{\clip(m 0 0 l 8 0 8 8 0 8)\clip(1,2,3,4)}x",
    );
    let both = both.styled.unwrap();
    assert!(both.clip.is_some(), "{both:?}");
    assert_eq!(both.shape_clip, clip(square, 1, false));
    // A drawing of nothing still clips; three numbers are neither.
    assert_eq!(shape(r"{\clip(n 1 1)}x"), clip("", 1, false));
    assert_eq!(shape(r"{\clip(1,2,3)}x"), None);
    assert_eq!(shape("x"), None);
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
    assert_eq!(clip(r"{\clip(1,2,3,4,5)}x"), None, "nor of five numbers");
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
    let moving = parse(r"{\move(0,0,1,1)\fad(1,1)\t(\c&HFF&)}x", None).unwrap();
    assert_eq!(moving.timed, None, "nor what it'd be read again for");
    // Placed by `\pos`, as FFmpeg writes CEA-608's rows, SRT's coordinates
    // and MicroDVD's `{o:}`, it's in the third of the canvas its point is
    // in, whatever its alignment.
    for (source, placement) in [
        (r"{\an7}{\pos(38,240)}row", Placement::Bottom),
        (r"{\an5}{\pos(192,144)}x", Placement::Middle),
        (r"{\pos(1,95)}x", Placement::Top),
        (r"{\pos(1,96)}x", Placement::Middle),
        (r"{\pos(1,192)}x", Placement::Bottom),
        (r"{\pos(1,-5)}x", Placement::Top),
        (r"{\pos(1,999)}x", Placement::Bottom),
        (r"{\move(1,250,1,0)}x", Placement::Bottom),
        (r"{\an8\pos(1)}x", Placement::Top),
    ] {
        assert_eq!(parse_ass(source).unwrap().placement, placement, "{source}");
    }
}

#[test]
fn without_a_script_underlines_strikeouts_colors_and_columns_are_kept() {
    let text = parse_ass(
        r"{\u1}under{\u0} {\s1}struck{\s0} {\c&H0000FF&}red{\1a&H80&\c&HFFFFFF&} white{\1c&H00FF00&}green",
    )
    .unwrap();
    let mut at = 0;
    let spans: Vec<_> = text
        .spans
        .iter()
        .map(|span| {
            let part = &text.text[at..at + span.len];
            at += span.len;
            (part, span.underline, span.strikeout, span.color)
        })
        .collect();
    assert_eq!(
        spans,
        [
            ("under", true, false, None),
            (" ", false, false, None),
            ("struck", false, true, None),
            (" ", false, false, None),
            ("red", false, false, Some(0xFF_00_00)),
            (" white", false, false, None),
            ("green", false, false, Some(0x00_FF_00)),
        ],
        "the style's fill, whatever its alpha, isn't a color of its own"
    );
    let script = script();
    let scripted = line(&script, "Default", [0; 3], r"{\u1\c&H0000FF&}x");
    assert_eq!(
        (scripted.spans[0].underline, scripted.spans[0].color),
        (true, None),
        "a script's colors are its looks'"
    );
    // Its column, or the third of the canvas its point is in.
    for (source, align) in [
        ("x", Align::Center),
        (r"{\an1}x", Align::Left),
        (r"{\an4}x", Align::Left),
        (r"{\an7}x", Align::Left),
        (r"{\an8}x", Align::Center),
        (r"{\an3}x", Align::Right),
        (r"{\an9}x", Align::Right),
        (r"{\a3}x", Align::Right),
        (r"{\a5}x", Align::Left),
        (r"{\an7\pos(192,1)}x", Align::Center),
        (r"{\pos(127,1)}x", Align::Left),
        (r"{\pos(128,1)}x", Align::Center),
        (r"{\pos(256,1)}x", Align::Right),
        (r"{\an1\pos(-5,1)}x", Align::Left),
        (r"{\an1\pos(999,1)}x", Align::Right),
        (r"{\move(300,1,1,1)}x", Align::Right),
    ] {
        assert_eq!(parse_ass(source).unwrap().align, align, "{source}");
    }
}

#[test]
fn a_tags_numbers_and_colors_are_read_as_libass_reads_them() {
    for (arg, n) in [
        ("20", 20.0),
        ("20px", 20.0),
        (" -2.5e1x", -25.0),
        ("+.5", 0.5),
        ("5.", 5.0),
        ("1e", 1.0),
        ("1e+", 1.0),
        ("5e+1", 50.0),
        ("5e-1", 0.5),
        ("x", 0.0),
        (".", 0.0),
        ("-", 0.0),
        ("1e99", f32::MAX),
        ("-1e99", -f32::MAX),
    ] {
        assert_eq!(float(arg), n, "{arg}");
    }
    for (arg, n) in [
        ("12", Some(12)),
        ("1.9", Some(1)),
        ("1x", Some(1)),
        (" -7", Some(-7)),
        ("+3", Some(3)),
        ("99999999999", Some(i32::MAX)),
        ("-99999999999", Some(i32::MIN)),
        ("99999999999999999999999", Some(i32::MAX)),
        ("-99999999999999999999999", Some(i32::MIN)),
        ("x", None),
        ("-", None),
    ] {
        assert_eq!(int(arg), n, "{arg}");
    }
    assert_eq!(whole("x"), 0);
    // Hex, past `&`s and capital `H`s, a trailing `&` or not.
    for (arg, color) in [
        ("&H0000FF&", 0xff00_0000),
        ("&HFF", 0xff00_0000),
        ("FF", 0xff00_0000),
        ("&H FF", 0xff00_0000),
        ("& HFF", 0),
        ("&H00FF00", 0x00ff_0000),
        ("255", 0x5502_0000),
        ("0xFF0000", 0x0000_ff00),
        ("&HFFFFFFFF", 0xffff_ff00),
        // No further than an `i32` goes.
        ("&H1000000FF", 0xffff_ff00),
        ("-1", 0xffff_ff00),
        ("&hFF&", 0),
        ("&Hnope&", 0),
    ] {
        assert_eq!(rgb(arg), color, "{arg}");
    }
    assert_eq!(
        (alpha("&H80&"), alpha("&H1FF"), alpha("x")),
        (0x80, 0xff, 0)
    );
}

#[test]
fn a_tags_arguments_are_read_as_libass_reads_them() {
    let script = script();
    let styled = |tags: &str| line(&script, "Default", [0; 3], &format!("{{{tags}}}x"));
    // Any tag takes parentheses, numbers are what they start with, and
    // spaces after a backslash are passed over.
    for (tags, outline) in [
        (r"\bord(3)", 3.0),
        (r"\bord3.5px", 3.5),
        (r"\bord 4", 4.0),
        ("\\ \tbord5", 5.0),
        (r"\bordx", 0.0),
        (r"\bord(,6)", 6.0),
        (r"\bord(7", 7.0),
    ] {
        assert_eq!(styled(tags).styled.unwrap().outline, [outline; 2], "{tags}");
    }
    for tags in [r"\b1x", r"\b1.9", r"\ b1", r"\b(1)"] {
        assert!(styled(tags).spans[0].bold, "{tags}");
    }
    // Empty ones are dropped, and a missing `)` is no matter.
    assert_eq!(styled(r"\pos(,5)").styled.unwrap().position, None);
    assert_eq!(
        styled(r"\pos( 1 , 2 ").styled.unwrap().position,
        Some((1.0, 2.0))
    );
    assert_eq!(
        styled(r"\pos(a,b)").styled.unwrap().position,
        Some((0.0, 0.0))
    );
    assert_eq!(
        styled(r"\clip(1.9,2,3,4)")
            .styled
            .unwrap()
            .clip
            .unwrap()
            .rect,
        [1.0, 2.0, 3.0, 4.0]
    );
    // Colors are hex.
    assert_eq!(styled(r"\cFF").spans[0].look.unwrap().fill, 0xff00_00ff);
    // Of more than 7, none are read: a fade of eight numbers isn't one.
    assert_eq!(styled(r"\fade(255,0,255,0,0,0,0,9)").timed, None);
    // Nor any but the first 8: a `\t`'s tags aren't its ninth.
    assert_eq!(
        styled(r"\t(1,2,3,4,5,6,7,8,\bord9)")
            .styled
            .unwrap()
            .outline,
        [Style::default().outline; 2]
    );
    // However big, a size is a number.
    assert_eq!(styled(r"\fs+9e99").styled.unwrap().size, f32::MAX);
    // A drawing's scale is more than 0.
    assert_eq!(parse_ass(r"{\p-1}ab").unwrap().text, "ab");
    assert_eq!(styled(r"\c&hFF&").spans[0].look.unwrap().fill, 0x0000_00ff);
}

#[test]
fn flags_weights_and_fonts_out_of_their_values_are_the_styles() {
    let script = script();
    let first = |style: &str, tags: &str| {
        let text = line(&script, style, [0; 3], &format!("{{{tags}}}x"));
        (text.spans[0], text.styled.unwrap().font)
    };
    // Sign is bold and italic and underlined, Default none of them.
    for (tags, bold) in [
        (r"\b0", false),
        (r"\b1", true),
        (r"\b100", false),
        (r"\b599", false),
        (r"\b600", true),
        (r"\b900", true),
        (r"\b2", true),
        (r"\b-1", true),
        (r"\b99", true),
        (r"\bx", true),
    ] {
        assert_eq!(first("Sign", tags).0.bold, bold, "{tags}");
    }
    for tags in [r"\i2", r"\i-1", r"\ix"] {
        assert!(first("Sign", tags).0.italic, "{tags}");
    }
    let (span, _) = first("Sign", r"\u2\s2");
    assert!(span.look.unwrap().underline && !span.look.unwrap().strikeout);
    let (span, _) = first("Default", r"\u1\s1\u2\s2");
    assert!(!span.look.unwrap().underline && !span.look.unwrap().strikeout);
    // `\fn0` is the style's; a leading `@` is vertical text, the font the
    // rest.
    assert_eq!(&*first("Sign", r"\fnTimes\fn0").1, "Georgia");
    assert_eq!(&*first("Sign", r"\fn@MS Gothic").1, "MS Gothic");
    assert_eq!(&*first("Sign", r"\fn 00").1, "00");
}

#[test]
fn alphas_without_a_value_are_the_styles() {
    let script = script();
    let text = line(
        &script,
        "Default",
        [0; 3],
        r"{\alpha&HFF&}a{\alpha}b{\alpha&HFF&\1a\4a}c",
    );
    let alphas: Vec<[u32; 4]> = text
        .spans
        .iter()
        .map(|span| {
            let look = span.look.unwrap();
            [look.fill, look.secondary, look.outline, look.shadow].map(|color| color & 0xff)
        })
        .collect();
    assert_eq!(
        alphas,
        [[0, 0, 0, 0], [255, 255, 255, 127], [255, 0, 0, 127]]
    );
}

#[test]
fn escaped_braces_are_braces_and_a_tab_a_space() {
    let text = parse_ass("a\\{b\\}c\td{\\i1}e").unwrap();
    assert_eq!(text.text, "a{b}c de");
    assert_eq!(
        styled(&text),
        [("a{b}c d", false, false), ("e", true, false)]
    );
    // A brace as FFmpeg writes one from other formats: escaped, then an
    // empty block so what follows isn't read as tags.
    assert_eq!(parse_ass(r"a\{{}\i1}b").unwrap().text, r"a{\i1}b");
    assert_eq!(parse_ass(r"\{{}").unwrap().text, "{");
}

fn styled(text: &Text) -> Vec<(&str, bool, bool)> {
    let mut at = 0;
    text.spans
        .iter()
        .map(|span| {
            let part = &text.text[at..at + span.len];
            at += span.len;
            (part, span.italic, span.bold)
        })
        .collect()
}

#[test]
fn parses_ass_markup() {
    let text = parse_ass(r"{\i1}Hello{\i0}\Nworld\hagain").unwrap();
    assert_eq!(text.text, "Hello\nworld\u{a0}again");
    assert_eq!(
        styled(&text),
        [("Hello", true, false), ("\nworld\u{a0}again", false, false)]
    );
    assert_eq!(text.placement, Placement::Bottom);

    let text = parse_ass(r"{\an8\b1}Top{\b0} line").unwrap();
    assert_eq!(text.placement, Placement::Top);
    assert_eq!(
        styled(&text),
        [("Top", false, true), (" line", false, false)]
    );

    // Font tags are ignored, drawings are skipped, spaces around lines are
    // dropped.
    let text =
        parse_ass(r"{\fnArial\fs20\bord2\pos(10,20)} One \N\N{\p1}m 0 0 l 1 1{\p0}Two ").unwrap();
    assert_eq!(text.text, "One\n\nTwo");
    assert_eq!(parse_ass(r"{\p1}m 0 0 l 10 10"), None);
    assert_eq!(parse_ass(r" \N "), None);
    // An unclosed brace is just text.
    assert_eq!(parse_ass("a { b").unwrap().text, "a { b");
    assert_eq!(parse_ass("{\\i1}a { b {").unwrap().text, "a { b {");
}

/// How many bytes `work` has lines looked through for a brace's close.
fn looked_at(work: impl FnOnce()) -> usize {
    LOOKED.with(|looked| looked.set(0));
    work();
    LOOKED.with(std::cell::Cell::get)
}

#[test]
fn a_line_of_braces_none_closes_is_read_in_one_go() {
    // Looked through for a close once, not again for each brace, which for
    // a million took minutes.
    let braces = "{".repeat(10_000);
    let mut read = None;
    let looked = looked_at(|| read = parse_ass(&braces));
    assert_eq!(read.unwrap().text.len(), braces.len());
    assert_eq!(looked, braces.len());
    // Braces that close are looked through as far as their close, each
    // byte once at most.
    let line = r"{\i1}a{\b1}b { c {";
    let looked = looked_at(|| assert_eq!(parse_ass(line).unwrap().text, "ab { c {"));
    assert!(looked <= line.len(), "{looked}");
}

#[test]
fn soft_breaks_hard_spaces_and_empty_lines_are_as_libass_lays_them_out() {
    // `\n` is a space, but where lines wrap only at line breaks.
    assert_eq!(parse_ass(r"a\nb").unwrap().text, "a b");
    let wrapping = |header: &str, text: &str| {
        let script = Script::parse(&format!("[Script Info]\n{header}"));
        let source = format!("0,0,Default,,0,0,0,,{text}");
        let dialogue = Dialogue::parse(&source);
        let text = parse(dialogue.text, Some((&script, &dialogue))).unwrap();
        (text.text.clone(), text.styled.unwrap().wrap)
    };
    assert_eq!(wrapping("", r"a\nb"), ("a b".into(), Wrap::Even));
    assert_eq!(
        wrapping("WrapStyle: 2", r"a\nb"),
        ("a\nb".into(), Wrap::Never)
    );
    // `\q` sets it from there on, its last the line's; out of range, it's
    // the script's.
    assert_eq!(
        wrapping("", r"a\n{\q2}b\nc{\q1}"),
        ("a b\nc".into(), Wrap::Full)
    );
    assert_eq!(
        wrapping("WrapStyle: 2", r"{\q1\q7}a\nb"),
        ("a\nb".into(), Wrap::Never)
    );
    assert_eq!(
        wrapping("WrapStyle: 1", r"{\q3}a"),
        ("a".into(), Wrap::EvenBelow)
    );
    assert_eq!(wrapping("WrapStyle: 2", r"{\q-1}a").1, Wrap::Never);
    // Past 3, rows aren't evened.
    assert_eq!(
        wrapping("WrapStyle: 9", r"a\nb"),
        ("a b".into(), Wrap::Full)
    );

    // `\h` stays at a line's ends, spaces don't, and empty lines are kept.
    assert_eq!(
        parse_ass(r" \hA\h \N\N B \N").unwrap().text,
        "\u{a0}A\u{a0}\n\nB\n"
    );
    assert_eq!(parse_ass(r"\h").unwrap().text, "\u{a0}");
    // A carriage return is passed over.
    assert_eq!(parse_ass("a\rb").unwrap().text, "ab");
    // An empty line's break looks like the line before.
    let text = parse_ass(r"{\i1}A\N\N{\i0}B").unwrap();
    assert_eq!(styled(&text), [("A\n", true, false), ("\nB", false, false)]);
    let text = parse_ass(r"{\i1}A{\i0}B\N\NC").unwrap();
    assert_eq!(
        styled(&text),
        [("A", true, false), ("B\n\nC", false, false)]
    );
    // Not like the spaces at its end.
    let text = parse_ass(r"{\i1}A{\i0} \N\NB").unwrap();
    assert_eq!(styled(&text), [("A\n", true, false), ("\nB", false, false)]);
    // A first one's like the first character.
    let script = Script::parse("");
    let dialogue = Dialogue::parse(r"0,0,Default,,0,0,0,,\N\NA");
    let text = parse(dialogue.text, Some((&script, &dialogue))).unwrap();
    assert_eq!(text.text, "\n\nA");
    assert!(text.spans.iter().all(|span| span.look.is_some()));
}

#[test]
fn a_line_collides_unless_it_is_placed_or_changes() {
    let script = script();
    let collides = |text: &str| {
        let styled = line(&script, "Default", [0; 3], text).styled.unwrap();
        styled.collides
    };
    assert!(collides("Hi"));
    assert!(collides(r"{\an8\fad(100,100)\k20\clip(1,2,3,4)}Hi"));
    // Tags with too few or too many to place it, as libass has them.
    assert!(collides(r"{\pos(1)\move(1,2,3)\org(1)\org(1,2,3)}Hi"));
    for fixed in [
        r"{\pos(1,2)}Hi",
        r"{\move(1,2,3,4)}Hi",
        r"Hi{\org(1,2)}",
        r"{\t(\1c&HFF&)}Hi",
        // Whatever a `\t` says.
        r"{\t}Hi",
        r"{\t(1,2,3,4,\bord2)}Hi",
    ] {
        assert!(!collides(fixed), "{fixed}");
    }
    // Its layer and ReadOrder are its event's.
    let dialogue = Dialogue::parse(r"12,-3,Default,,0,0,0,,Hi");
    let text = parse(dialogue.text, Some((&script, &dialogue))).unwrap();
    let styled = text.styled.unwrap();
    assert_eq!((styled.layer, styled.read_order), (-3, Some(12)));
    let dialogue = Dialogue::parse(r"Dialogue: 4,0:00:01.00,0:00:02.00,Default,,0,0,0,,Hi");
    let text = parse(dialogue.text, Some((&script, &dialogue))).unwrap();
    let styled = text.styled.unwrap();
    assert_eq!((styled.layer, styled.read_order), (4, None));
}

/// `text` as a line of `script` in its Default style, with the Effect
/// `effect`.
fn effected(script: &Script, effect: &str, text: &str) -> Text {
    let source = format!("0,0,Default,,0,0,0,{effect},{text}");
    let dialogue = Dialogue::parse(&source);
    parse(dialogue.text, Some((script, &dialogue))).unwrap()
}

#[test]
fn a_banner_or_scroll_moves_its_line_as_it_shows_and_never_collides() {
    let script = script();
    let text = effected(&script, "Banner;10", "Hi");
    let styled = text.styled.as_ref().unwrap();
    let scroll = styled.scroll.as_deref().unwrap();
    assert_eq!(
        (scroll.direction, scroll.delay, scroll.since),
        (ScrollDirection::Left, 10, 0)
    );
    assert!(!styled.collides);
    let timed = text.timed.as_ref().expect("a line that moves as it shows");
    let later = at(timed, Moment::new(1.5, None)).unwrap();
    assert_eq!(later.styled.unwrap().scroll.unwrap().since, 1500);
    let up = effected(&script, r"Scroll up;1;2;3", r"{\pos(5,6)}Hi");
    let styled = up.styled.unwrap();
    assert_eq!(styled.scroll.unwrap().direction, ScrollDirection::Up);
    assert_eq!(styled.position, Some((5.0, 6.0)));
    // An effect that isn't one, still.
    let still = effected(&script, "Banner", "Hi");
    assert!(still.timed.is_none());
    assert!(still.styled.unwrap().scroll.is_none());
    // Without a script, nothing moves it.
    assert!(parse_ass("Hi").unwrap().styled.is_none());
}

#[test]
fn a_banner_wraps_only_at_line_breaks_unless_its_q_says() {
    let script = script();
    let banner = |text: &str| {
        let text = effected(&script, "Banner;10", text);
        (text.text.clone(), text.styled.unwrap().wrap)
    };
    assert_eq!(banner(r"a\nb c"), ("a\nb c".to_owned(), Wrap::Never));
    assert_eq!(banner(r"a{\q1}\nb"), ("a b".to_owned(), Wrap::Full));
    // A `\q` out of its values is the script's.
    assert_eq!(banner(r"{\q9}a\nb"), ("a b".to_owned(), Wrap::Even));
    let scroll = effected(&script, "Scroll down;1;2;3", r"a\nb");
    assert_eq!(
        (scroll.text, scroll.styled.unwrap().wrap),
        ("a b".to_owned(), Wrap::Even)
    );
}

#[test]
fn a_scroll_shows_only_between_its_heights() {
    let script = script();
    let clip = |effect: &str, text: &str| effected(&script, effect, text).styled.unwrap().clip;
    let within = |rect: [f32; 4]| {
        Some(Clip {
            rect,
            inverse: false,
        })
    };
    let up = "Scroll up;300;100;10";
    assert_eq!(clip(up, "Hi"), within([0.0, 100.0, 640.0, 300.0]));
    assert_eq!(
        clip("Scroll down;100;300;10", "Hi"),
        within([0.0, 100.0, 640.0, 300.0])
    );
    // Within its canvas, its clip too, and outside it, or nowhere.
    assert_eq!(
        clip("Scroll up;-50;500;10", "Hi"),
        within([0.0, 0.0, 640.0, 360.0])
    );
    assert_eq!(
        clip(up, r"{\clip(300,350,10,50)}Hi"),
        within([10.0, 100.0, 300.0, 300.0])
    );
    assert_eq!(
        clip(up, r"{\iclip(10,150,300,200)}Hi"),
        Some(Clip {
            rect: [10.0, 150.0, 300.0, 200.0],
            inverse: true
        })
    );
    assert_eq!(
        clip(up, r"{\clip(0,0,640,50)}Hi"),
        within([0.0, 100.0, 640.0, 100.0])
    );
    // A banner's is its own.
    assert_eq!(clip("Banner;10", "Hi"), None);
    assert_eq!(
        clip("Banner;10", r"{\clip(1,2,3,4)}Hi"),
        within([1.0, 2.0, 3.0, 4.0])
    );
}

#[test]
fn without_a_script_a_line_is_sized_by_its_first_letter_and_in_its_tags_fonts() {
    // As its first letter's size is to its style's, libass's 18, as
    // FFmpeg writes SubRip's and SAMI's `<font size>`.
    assert_eq!(parse_ass(r"  {\fs36}Big {\fs9}small").unwrap().size, 2.0);
    assert_eq!(parse_ass(r"{\fs9} {\fs36}Big").unwrap().size, 2.0);
    // Grown by a tenth of its size each.
    assert_eq!(parse_ass(r"{\fs+5}x").unwrap().size, 1.5);
    assert_eq!(parse_ass("x").unwrap().size, 1.0);
    // None, or less, is its style's.
    assert_eq!(parse_ass(r"{\fs0}x").unwrap().size, 1.0);
    assert_eq!(parse_ass(r"{\fs-20}x").unwrap().size, 1.0);
    let text = parse_ass(r"{\fnCourier}mono {\fn}plain {\fnTimes}serif {\fnCourier}mono").unwrap();
    assert_eq!(text.fonts, [Arc::from("Courier"), Arc::from("Times")]);
    let fonts: Vec<_> = looks(&text)
        .into_iter()
        .map(|(part, span)| (part, span.font))
        .collect();
    assert_eq!(
        fonts,
        [("mono ", 1), ("plain ", 0), ("serif ", 2), ("mono", 1)]
    );
    // Its style's is the settings'.
    let own = parse_ass(r"{\fnArial}x{\r}y").unwrap();
    assert!(own.fonts.is_empty());
    assert_eq!(own.spans.len(), 1);
    // From a track's defaults, whose size is 40 and font Serif.
    let defaults = Defaults::of(&header("&Hffffff", "0", 2));
    let defaulted = parse_defaulted(r"{\fs60\fnSerif}x", &defaults).unwrap();
    assert_eq!((defaulted.size, defaulted.fonts.len()), (1.5, 0));
    let sizeless = Defaults::of(&header("&Hffffff", "0", 2).replace("Serif,40", "Serif,0"));
    assert_eq!(parse_defaulted(r"{\fs20}x", &sizeless).unwrap().size, 1.0);
    // A script's lines are sized and in fonts as their script has them.
    let script = script();
    let scripted = line(&script, "Default", [0; 3], r"{\fs99\fnCourier}x");
    assert_eq!(
        (scripted.size, &*scripted.fonts),
        (1.0, &[Arc::from("Courier")][..])
    );
    assert_eq!(scripted.spans[0].font, 1);
    let styled = scripted.styled.unwrap();
    assert_eq!((styled.size, &*styled.font), (99.0, "Courier"));
}

#[test]
fn under_a_script_each_letter_is_in_its_own_font_and_size() {
    let script = script();
    let text = line(
        &script,
        "Default",
        [0; 3],
        r"Big{\fs40}ger {\fnCourier}mono{\fscy200} tall{\fscy0}gone{\r}back",
    );
    assert_eq!(text.fonts, [Arc::from("Arial"), Arc::from("Courier")]);
    let sized: Vec<_> = looks(&text)
        .into_iter()
        .map(|(part, span)| (part, span.font, span.look.unwrap().size))
        .collect();
    // As tall as its `\fs` times its `\fscy`, or its `\fs` where that's
    // none.
    assert_eq!(
        sized,
        [
            ("Big", 1, 20.0),
            ("ger ", 1, 40.0),
            ("mono", 2, 40.0),
            (" tall", 2, 80.0),
            ("gone", 2, 40.0),
            ("back", 1, 20.0),
        ]
    );
    // The line is as its first letter is.
    let styled = text.styled.unwrap();
    assert_eq!((&*styled.font, styled.size), ("Arial", 20.0));
    // Changed as it shows.
    let size = |tags: &str| {
        line_at(&script, tags, 500, 1000).spans[0]
            .look
            .unwrap()
            .size
    };
    assert_eq!(size(r"{\t(0,1000,\fs40)}x"), 30.0);
    assert_eq!(size(r"{\t(0,1000,\fscy300)}x"), 40.0);
    let grown = line(&script, "Default", [0; 3], r"{\fs+5}x");
    assert_eq!(grown.spans[0].look.unwrap().size, 30.0);
}

/// A header as FFmpeg writes one for a text track, its Default style in
/// `fill` (`&HBBGGRR`), bold, italic and underlined as `on` (`0` or `-1`),
/// at `alignment`.
fn header(fill: &str, on: &str, alignment: u8) -> String {
    format!(
        "[Script Info]\nScriptType: v4.00+\nPlayResX: 384\nPlayResY: 288\n\n[V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, \
         BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, \
         BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
         Style: Default,Serif,40,{fill},{fill},&H0,&H0,{on},{on},{on},0,100,100,0,0,1,1,0,\
         {alignment},10,10,10,1\n\n[Events]\n"
    )
}

#[test]
fn a_tracks_defaults_start_its_lines_as_without_a_script() {
    let defaults = Defaults::of(&header("&H0000FF", "-1", 7));
    let source = r"Red{\i0\u0} plain{\c&HFFFFFF&} white{\r} again";
    let text = parse_defaulted(source, &defaults).unwrap();
    // In Settings' size and font.
    assert_eq!(text.styled, None);
    assert_eq!((text.placement, text.align), (Placement::Top, Align::Left));
    let span = |len, italic, underline, color| Span {
        len,
        italic,
        bold: true,
        underline,
        strikeout: false,
        color,
        background: None,
        look: None,
        font: 0,
    };
    let red = Some(0xFF_0000);
    assert_eq!(
        looks(&text),
        [
            ("Red", span(3, true, true, red)),
            (" plain", span(6, false, false, red)),
            (" white", span(6, false, false, None)),
            (" again", span(6, true, true, red)),
        ]
    );
    // FFmpeg's own, which every other text track has, are none.
    let own = Defaults::of(&header("&Hffffff", "0", 2));
    for source in [source, r"{\an9}Up {\b1}here"] {
        assert_eq!(
            parse_defaulted(source, &own),
            parse(source, None),
            "{source}"
        );
        assert_eq!(
            parse_defaulted(source, &Defaults::default()),
            parse(source, None)
        );
    }
}

#[test]
fn an_event_is_read_by_its_script_else_from_its_tracks_defaults() {
    let mut script = script();
    let event = r"0,0,Sign,,1,2,3,,{\i0}Exit";
    assert_eq!(
        parse_event(event, Some(&mut script), &Defaults::default()),
        Some(line(&script, "Sign", [1, 2, 3], r"{\i0}Exit"))
    );
    let defaults = Defaults::of(&header("&H0000FF", "-1", 7));
    assert_eq!(
        parse_event(event, None, &defaults),
        parse_defaulted(r"{\i0}Exit", &defaults)
    );
}

#[test]
fn drawings_are_read_where_they_are_each_a_no_break_space() {
    let script = script();
    let drawn = |at: usize, source: &str, scale: i32, lowered: f32| Drawn {
        at,
        drawing: Arc::new(Drawing::parse(source, scale)),
        lowered,
    };
    let square = "m 0 0 l 8 0 8 8";
    let text = line(
        &script,
        "Default",
        [0; 3],
        r"a{\p1}m 0 0 l 8 0 8 8{\p0}b{\p2}m 0 0 l 8 0 8 8",
    );
    assert_eq!(text.text, "a\u{a0}b\u{a0}");
    assert_eq!(
        text.styled.unwrap().drawings,
        [drawn(1, square, 1, 0.0), drawn(4, square, 2, 0.0)]
    );
    let drawings = |source: &str| {
        let text = line(&script, "Default", [0; 3], source);
        let drawings = text.styled.unwrap().drawings;
        assert!(
            drawings
                .iter()
                .all(|drawn| text.text[drawn.at..].starts_with('\u{a0}')),
            "{:?} {drawings:?}",
            text.text
        );
        drawings
    };
    // As far as the next brace, one that isn't closed too, which starts
    // the next.
    assert_eq!(
        drawings(r"{\p1}m 0 0 l 8 0 8 8{ m 0 0 l 4 0 4 4"),
        [
            drawn(0, square, 1, 0.0),
            drawn(2, "m 0 0 l 4 0 4 4", 1, 0.0)
        ]
    );
    // A `\r` leaves it drawing; `\p` of 0 or less ends it.
    assert_eq!(
        drawings(r"{\p1}m 0 0 l 8 0 8 8{\r}m 0 0 l 4 0 4 4").len(),
        2
    );
    assert_eq!(drawings(r"{\p1}m 0 0 l 8 0 8 8{\p-1}m 0 0").len(), 1);
    assert_eq!(drawings(r"{\p1\p0}m 0 0 l 8 0 8 8"), []);
    assert_eq!(drawings(r"{\p1\p}m 0 0 l 8 0 8 8"), []);
    // Lowered by `\pbo` in its units, cut to whole 64ths of one, as libass
    // cuts it, whichever comes first.
    assert_eq!(
        drawings(r"{\pbo10\p2}m 0 0 l 8 0 8 8"),
        [drawn(0, square, 2, 5.0)]
    );
    let lowered = |pbo: &str| drawings(&format!(r"{{\p1\pbo{pbo}}}{square}"))[0].lowered;
    assert_eq!(
        [
            lowered("2.5"),
            lowered("0.01"),
            lowered("-0.5"),
            lowered("")
        ],
        [2.5, 0.0, -0.5, 0.0]
    );
    // Where its space is in the line built, after spaces dropped around a
    // line break.
    let text = line(
        &script,
        "Default",
        [0; 3],
        r" a \N {\p1}m 0 0 l 8 0 8 8{\p0} b",
    );
    assert_eq!(text.text, "a\n\u{a0} b");
    assert_eq!(text.styled.unwrap().drawings[0].at, 2);
}

#[test]
fn a_drawing_first_in_a_line_is_its_first_letter() {
    let script = script();
    let text = line(
        &script,
        "Default",
        [0; 3],
        r"{\bord5\p1}m 0 0 l 8 0 8 8{\p0\bord1}x",
    );
    assert_eq!(text.styled.unwrap().outline, [5.0; 2]);
}

#[test]
fn a_placed_line_is_drawn_at_its_scripts_size() {
    let script = script();
    let sized = |source: &str| {
        let text = line(&script, "Default", [0; 3], source);
        text.styled.unwrap().script_sized
    };
    assert!(sized(r"{\pos(10,20)}Sign"));
    assert!(sized(r"{\move(10,20,30,40)}Moving"));
    assert!(!sized("Dialogue"));
    assert!(!sized(r"{\an8\org(10,20)\frz30\fscx50}Turned"));
    // All the while it moves.
    let moving = line(&script, "Default", [0; 3], r"{\move(10,20,30,40)}Moving");
    let halfway = at(&moving.timed.unwrap(), Moment::new(0.5, Some(1.0))).unwrap();
    assert!(halfway.styled.unwrap().script_sized);
}

/// Whether the line of `source` in `style`, the next of `script`, is
/// drawn at its script's size.
fn script_sized(script: &mut Script, style: &str, source: &str) -> bool {
    let event = format!("0,0,{style},,0,0,0,,{source}");
    let text = parse_event(&event, Some(script), &Defaults::default()).unwrap();
    text.styled.unwrap().script_sized
}

#[test]
fn a_line_of_a_style_most_of_whose_lines_are_placed_is_drawn_at_its_scripts_size() {
    let mut track = script();
    // A karaoke template's effects, then its line, which they're placed
    // over the syllables of.
    assert!(script_sized(&mut track, "Sign", r"{\pos(10,20)}Z"));
    assert!(script_sized(&mut track, "Sign", r"{\move(10,20,30,40)}a"));
    assert!(script_sized(&mut track, "Sign", r"{\k20}Za{\k30}n"));
    // Two of four placed isn't most.
    assert!(!script_sized(&mut track, "Sign", "ko"));
    assert!(script_sized(&mut track, "Sign", r"{\pos(10,20)}ku"));
    assert!(script_sized(&mut track, "Sign", r"{\pos(10,20)}na"));

    // Each style's lines are counted apart, a style the script hasn't as
    // its Default.
    assert!(!script_sized(&mut track, "Default", "Dialogue"));
    for _ in 0..3 {
        assert!(script_sized(&mut track, "Missing", r"{\pos(10,20)}Sign"));
    }
    assert!(script_sized(&mut track, "Default", "Under the signs"));
    assert!(script_sized(&mut track, "Sign", "Zankokuna"));

    // Lines read without their track aren't counted.
    let mut placed = script();
    for _ in 0..3 {
        line(&placed, "Default", [0; 3], r"{\pos(10,20)}Sign");
    }
    assert!(!script_sized(&mut placed, "Default", "Dialogue"));
}

#[test]
fn a_faded_line_of_a_style_mostly_placed_is_drawn_at_its_scripts_size_as_it_fades() {
    let mut script = script();
    script_sized(&mut script, "Sign", r"{\pos(10,20)}Z");
    script_sized(&mut script, "Sign", r"{\pos(10,20)}a");
    let event = r"0,0,Sign,,0,0,0,,{\fad(100,100)}Zan";
    let text = parse_event(event, Some(&mut script), &Defaults::default()).unwrap();
    assert!(text.styled.unwrap().script_sized);
    let faded = at(&text.timed.unwrap(), Moment::new(0.05, Some(1.0))).unwrap();
    assert!(faded.styled.unwrap().script_sized);
}

#[test]
fn outlines_and_shadows_reach_no_further_than_the_canvas() {
    // 640 × 360.
    let script = script();
    let borders = |tags: &str| {
        let text = line(&script, "Default", [0; 3], &format!("{{{tags}}}x"));
        let styled = text.styled.unwrap();
        (styled.outline, styled.shadow)
    };
    assert_eq!(borders(r"\bord3e38\shad1e30"), ([640.0; 2], [640.0; 2]));
    assert_eq!(borders(r"\xshad-1e9\yshad1e9"), ([2.0; 2], [-640.0, 640.0]));
    assert_eq!(
        borders(r"\ybord640\xshad-640"),
        ([2.0, 640.0], [-640.0, 1.5])
    );
    // Nor as a transition goes there.
    let text = line_at(&script, r"{\t(\bord1e30\xshad-1e30)}x", 500, 1000);
    let styled = text.styled.unwrap();
    assert_eq!((styled.outline, styled.shadow[0]), ([640.0; 2], -640.0));
    // A style's own, on the canvas a script says nothing of: 384 × 288.
    let script = Script::parse(&format!(
        "[Script Info]\nScriptType: v4.00+\n\n[V4+ Styles]\n{FORMAT_LINE}\n\
         Style: Wide,Arial,20,&H00FFFFFF,&H000000FF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,1e9,1e9,2,10,12,14,1\n"
    ));
    let styled = line(&script, "Wide", [0; 3], "x").styled.unwrap();
    assert_eq!((styled.outline, styled.shadow), ([384.0; 2], [384.0; 2]));
}

#[test]
fn a_row_without_letters_has_its_spaces_and_its_break() {
    let script = script();
    // Of each blank, which row it's in, whether it's a space, and whether
    // it's 9 high.
    let blanks = |text: &str| -> Vec<(usize, bool, bool)> {
        let styled = line(&script, "Default", [0; 3], text).styled.unwrap();
        let blanks = styled.blanks.iter();
        blanks
            .map(|blank| (blank.part, blank.space, blank.size == 9.))
            .collect()
    };
    assert_eq!(
        blanks(r"a\N  {\fs9} \N\Nb"),
        [
            (1, true, false),
            (1, true, true),
            (1, false, true),
            (2, false, true),
        ]
    );
    // One with letters, or a drawing, has none, before them or after.
    assert_eq!(blanks(r" a \N b \N{\p1}m 0 0 l 9 9{\p0} \N c"), []);
}
