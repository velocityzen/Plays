use hegel::TestCase;

use super::*;
use crate::cue::properties::assert_well_formed;
use crate::testing::broken_text;

/// A file of what WebVTT has: styles, a region, notes, and cues placed
/// and marked up.
const WHOLE: &str = r#"WEBVTT - A title

STYLE
@import url("a.css");
::cue { color: #ff0; font: italic bold 1.5em/2 "Fira Sans", serif; }
::cue(b.loud, v[voice="Ann \41"]) { background: rgba(0 10% 255 / 0.5) }
/* a comment */
::cue(#one):past { color: hsl(120deg, 50%, 50%); text-shadow: 1px 1px red }

REGION
id:top
width:40%
lines:3
regionanchor:0%,100%
viewportanchor:10%,90%
scroll:up

NOTE
A note
of two lines

one
00:01.000 --> 00:04.500 region:top align:start
<v.loud Ann A>Hi &amp; <b.loud>bye</b></v>

01:00:02.000 --> 01:00:03.000 line:-2,end position:10%,line-left size:35%
<00:00:02.500><c.yellow.bg_blue>One</c> <lang ja><ruby>two<rt>2</rt></ruby></lang>
&lt;three&#65;&#x1F600;

00:05.000 --> 00:06.000 vertical:rl line:50%
<i>Down</i> <u>the side</u>
"#;

/// A broken file is read or refused: cues of well-formed text in the
/// order they show, each for a while.
#[hegel::test]
fn a_broken_file_reads_as_whole_cues_or_not_at_all(tc: TestCase) {
    let Some(file) = File::read(&broken_text(&tc, WHOLE)) else {
        return;
    };
    let mut last = f64::NEG_INFINITY;
    for cue in &file.cues {
        assert!(last <= cue.start && cue.start < cue.end, "{cue:?}");
        last = cue.start;
        assert_well_formed(&cue.text);
    }
}
