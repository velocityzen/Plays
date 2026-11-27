//! What the benchmarks read and show: a script and its lines as a fansub
//! has them.

// Each benchmark takes what it needs of these.
#![allow(dead_code)]

use subtitles::Text;
use subtitles::ass::{self, Dialogue, Script};

/// A script's header: 1920 × 1080, a Default style outlined and shadowed,
/// and a Sign style at the top.
pub const HEADER: &str = "[Script Info]\nScriptType: v4.00+\nPlayResX: 1920\nPlayResY: 1080\n\n\
    [V4+ Styles]\n\
    Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, \
    BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, \
    BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
    Style: Default,Helvetica,72,&H00FFFFFF,&H0000FFFF,&H00000000,&H80000000,0,0,0,0,\
    100,100,0,0,1,3,1,2,60,60,50,1\n\
    Style: Sign,Helvetica,56,&H00FFFFFF,&H0000FFFF,&H00402000,&H80000000,-1,0,0,0,\
    100,100,0,0,1,2,0,8,40,40,40,1\n";

/// A line as FFmpeg gives it (ReadOrder, Layer, Style, Name, margins,
/// Effect, Text): two rows, italics and a color.
pub const LINE: &str =
    r"0,0,Default,,0,0,0,,{\i1}Where{\i0} are you going,\Nso {\c&H00FFFF&}late{\r} at night?";

/// A sign that moves across the picture and fades in and out.
pub const MOVING: &str = r"1,0,Sign,,0,0,0,,{\move(300,200,1600,200)\fad(200,200)}Somewhere else";

/// Sung a syllable at a time.
pub const KARAOKE: &str =
    r"2,0,Default,,0,0,0,,{\k30}Ho{\k25}shi {\kf60}no {\k40}ka{\ko50}ke{\k35}ra";

/// The script the lines are of.
pub fn script() -> Script {
    Script::parse(HEADER)
}

/// `line` of `script`, read.
pub fn line(script: &Script, line: &str) -> Text {
    let dialogue = Dialogue::parse(line);
    ass::parse(dialogue.text, Some((script, &dialogue))).expect("a line with words in it")
}
