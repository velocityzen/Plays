use std::fs;
use std::sync::atomic::AtomicBool;

use subtitles::Text;
use subtitles::ass::{self, Moment};

use crate::files::test_folder;
use crate::media::external::SubtitleFile;

/// The texts of the cues in a subtitle file named `name`, made of
/// `contents`.
fn decoded(name: &str, contents: &str) -> Vec<Text> {
    let folder = test_folder(name);
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    fs::write(&path, contents).unwrap();
    let (mut decoder, mut file) =
        SubtitleFile::open(&path, 0, None, &AtomicBool::new(false)).unwrap();
    let mut texts = Vec::new();
    while let Some(packet) = file.next(f64::INFINITY) {
        let content = decoder.decode(packet, 0.0).and_then(|cue| cue.content);
        texts.extend(content.iter().flat_map(|content| content.texts.clone()));
    }
    texts
}

#[test]
fn an_ass_files_lines_keep_how_its_script_draws_them() {
    let script = "[Script Info]\nScriptType: v4.00+\nPlayResX: 640\nPlayResY: 360\n\n\
                  [V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, Alignment, \
                  MarginL, MarginR, MarginV\n\
                  Style: Default,Georgia,24,&H0000FFFF,2,10,10,10\n\
                  Style: Sign,Courier,30,&H00FF0000,8,10,10,25\n\n\
                  [Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, \
                  Effect, Text\n\
                  Dialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,Hello {\\c&H0000FF&}red\n\
                  Dialogue: 0,0:00:03.00,0:00:04.00,Sign,,0,0,40,,{\\pos(320,40)}Sign\n\
                  Dialogue: 0,0:00:05.00,0:00:06.00,Sign,,0,0,40,,{\\move(0,0,100,0)}Moving\n";
    let texts = decoded("styled.ass", script);
    assert_eq!(texts.len(), 3, "{texts:?}");
    let fills: Vec<u32> = texts[0]
        .spans
        .iter()
        .map(|span| span.look.unwrap().fill)
        .collect();
    assert_eq!(texts[0].text, "Hello red");
    assert_eq!(fills, [0xffff_00ff, 0xff00_00ff]);
    let styled = texts[0].styled.as_ref().unwrap();
    assert_eq!(
        (styled.canvas, &*styled.font, styled.size, styled.alignment),
        ((640.0, 360.0), "Georgia", 24.0, 2)
    );
    let styled = texts[1].styled.as_ref().unwrap();
    assert_eq!(
        (
            &*styled.font,
            styled.alignment,
            styled.margins,
            styled.position
        ),
        ("Courier", 8, [10.0, 10.0, 40.0], Some((320.0, 40.0)))
    );
    // A line that moves is read again in its style, with its margins.
    let moment = Moment {
        since: 500,
        duration: 1000,
    };
    let moving = ass::at(texts[2].timed.as_ref().unwrap(), moment).unwrap();
    let styled = moving.styled.unwrap();
    assert_eq!(
        (&*styled.font, styled.margins, styled.position),
        ("Courier", [10.0, 10.0, 40.0], Some((50.0, 0.0)))
    );

    // Another format's header is FFmpeg's own, so its lines are as the
    // settings style them.
    let srt = "1\n00:00:01,000 --> 00:00:02,000\n<font color=\"red\">Hi</font> <i>there</i>\n";
    let texts = decoded("plain.srt", srt);
    assert_eq!(texts[0].text, "Hi there");
    assert_eq!(texts[0].styled, None);
    assert!(texts[0].spans.iter().all(|span| span.look.is_none()));
    assert!(texts[0].spans.last().unwrap().italic);
}
