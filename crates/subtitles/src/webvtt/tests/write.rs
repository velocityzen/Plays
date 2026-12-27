use super::*;
use crate::ass::parse_ass;
use crate::webvtt::CueBox;

fn text(source: &str) -> Text {
    parse_ass(source).expect("words")
}

#[test]
fn writes_cues_where_they_go_their_words_escaped() {
    let mut out = String::new();
    write_header(&mut out, Some(900_000));
    write_cue(&mut out, (0.2, 1.0), &[text(r"A & <B>\N{\i1}leaning")]);
    write_cue(&mut out, (3661.5, 3662.0), &[text(r"{\an7}late")]);
    write_cue(
        &mut out,
        (3663.0, 3664.0),
        &[text(r"{\an6}aside"), text("below")],
    );
    let mut boxed = text(r"{\an7}boxed");
    boxed.cue_box = CueBox::parse("line:10% align:right");
    write_cue(&mut out, (5.0, 6.0), &[boxed]);
    write_cue(&mut out, (7.0, 8.0), &[]);
    assert_eq!(
        out,
        "WEBVTT\nX-TIMESTAMP-MAP=MPEGTS:900000,LOCAL:00:00:00.000\n\n\
         00:00:00.200 --> 00:00:01.000\nA &amp; &lt;B&gt;\n<i>leaning</i>\n\n\
         01:01:01.500 --> 01:01:02.000 line:0 position:5% align:left\nlate\n\n\
         01:01:03.000 --> 01:01:04.000 line:50%,center position:95% align:right\naside\nbelow\n\n\
         00:00:05.000 --> 00:00:06.000 line:10%,start align:right\nboxed\n\n\
         00:00:07.000 --> 00:00:08.000\n\n\n"
    );
    let mut plain = String::new();
    write_header(&mut plain, None);
    assert_eq!(plain, "WEBVTT\n\n");
}
