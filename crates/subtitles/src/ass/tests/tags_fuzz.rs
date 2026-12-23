use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::cue::properties::assert_well_formed;
use crate::testing::broken_text;

/// A script's header: its size, styles, the fields of its lines, and a
/// font.
const HEADER: &str = "[Script Info]
; a comment
ScriptType: v4.00+
PlayResX: 640
PlayResY: 360
LayoutResX: 1920
LayoutResY: 1080
WrapStyle: 0
ScaledBorderAndShadow: yes
YCbCr Matrix: TV.709

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Default,Arial,20,&H00FFFFFF,&H000000FF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,1.5,2,10,12,14,1
Style: Sign,@Georgia,30,&H0000FFFF,&H000000FF,&H00FF0000,&H00000000,-1,1,1,0,120,80,1.5,-30,3,1,0,8,5,6,7,128

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text

[Fonts]
fontname: a.ttf
!!%!4!!5
";

/// Lines, as FFmpeg gives them, with every kind of tag.
const LINES: [&str; 6] = [
    r"0,0,Default,,0,0,0,,{\an8\pos(320,40)\fad(200,300)}One\Ntwo\hthree\nfour",
    r"1,1,Sign,Ann,10,20,30,,{\move(0,0,640,360,100,900)\t(0,500,1.5,\fs40\1c&HFF00FF&\frz90)}Go",
    r"2,0,*Default,,0,0,0,Banner;30;1;50,{\k20}ka{\kf30}ra{\ko10}o{\kt50\K40}ke",
    r"3,-1,Default,,0,0,0,Scroll up;100;300;20,{\p1\clip(2,m 0 0 l 100 0 100 100 b 1 2 3 4 5 6)}m 0 0 l 50 0 50 50 0 50{\p0}x",
    r"4,0,none,,0,0,0,,{\b700\i1\u1\s1\bord2.5\xshad-3\blur2\be3\fscx50\fsp-2\fax0.3\frx20\org(1,2)\q2}a{\rSign}b{\r}c",
    r"5,0,Default,,0,0,0,,{\fade(255,0,128,0,100,800,1000)\iclip(10,20,300,200)\alpha&H80&\3a&HFF&\fnFira Sans\fe128}d {\a6}e",
];

/// A broken line of a broken script is well-formed text, at its start and
/// at any moment into it, and none of its numbers is infinite or none.
#[hegel::test]
fn a_broken_line_reads_as_whole_text_or_none(tc: TestCase) {
    let header = tc.draw(gs::booleans());
    let header = if header {
        broken_text(&tc, HEADER)
    } else {
        HEADER.to_owned()
    };
    let mut script = Script::parse(&header);
    let (width, height) = script.canvas;
    assert!(width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0);
    let line = broken_text(&tc, tc.draw(gs::sampled_from(LINES.to_vec())));
    let Some(text) = parse_event(&line, Some(&mut script), &Defaults::default()) else {
        return;
    };
    let milliseconds = || gs::integers::<i64>().min_value(0).max_value(100_000);
    let moment = Moment {
        since: tc.draw(milliseconds()),
        duration: tc.draw(milliseconds()),
    };
    let later = text.timed.as_ref().and_then(|timed| at(timed, moment));
    for text in [Some(text), later].into_iter().flatten() {
        assert_well_formed(&text);
        for look in text.spans.iter().filter_map(|span| span.look) {
            assert!(look.outline_width.iter().all(|&width| width >= 0.0));
            assert!(look.shadow_offset.iter().all(|offset| offset.is_finite()));
        }
        let styled = text.styled.expect("a script's line is styled");
        assert!(styled.size.is_finite());
        assert!(styled.margins.iter().all(|margin| margin.is_finite()));
        let places = [styled.position, styled.origin];
        for (x, y) in places.into_iter().flatten() {
            assert!(x.is_finite() && y.is_finite());
        }
    }
}
