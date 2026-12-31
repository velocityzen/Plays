use super::*;

use std::sync::atomic::AtomicBool;
use std::sync::mpsc;

use subtitles::testing::{
    mov_text_entry, mov_text_mp4, mov_text_mp4_on, mov_text_sample, webvtt_mkv, webvtt_mp4,
};
use subtitles::text::parse_plain;
use subtitles::webvtt::CueBox;
use subtitles::{Align, Placement};

/// Where a cue goes: its row, and its column.
type Placed = (Placement, Align);

const BOTTOM: Placed = (Placement::Bottom, Align::Center);
const TOP: Placed = (Placement::Top, Align::Center);
const TOP_LEFT: Placed = (Placement::Top, Align::Left);
const TOP_RIGHT: Placed = (Placement::Top, Align::Right);
const MIDDLE_LEFT: Placed = (Placement::Middle, Align::Left);
const MIDDLE_RIGHT: Placed = (Placement::Middle, Align::Right);

/// A run of words, and whether they're italic and bold.
fn span(text: &str, italic: bool, bold: bool) -> (String, bool, bool) {
    (text.into(), italic, bold)
}

/// A cue's words, in runs of the same italics and bold, each text's from
/// a line of its own.
fn spans(cue: &Cue) -> Vec<(String, bool, bool)> {
    let mut runs: Vec<(String, bool, bool)> = Vec::new();
    let mut push = |words: &str, italic, bold| match runs.last_mut() {
        Some(last) if (last.1, last.2) == (italic, bold) => last.0.push_str(words),
        _ => runs.push(span(words, italic, bold)),
    };
    for (number, text) in cue.texts.iter().enumerate() {
        if number > 0 {
            push("\n", false, false);
        }
        let mut at = 0;
        for part in &text.spans {
            push(&text.text[at..at + part.len], part.italic, part.bold);
            at += part.len;
        }
    }
    runs
}

/// Where a cue goes: where its first text does.
fn placed(cue: &Cue) -> Placed {
    cue.texts
        .first()
        .map_or(BOTTOM, |text| (text.placement, text.align))
}

#[test]
fn writes_the_cues_showing_as_webvtt_and_all_of_them_as_srt() {
    let cue = |start, end, source| Cue {
        start,
        end,
        texts: subtitles::ass::parse_ass(source).into_iter().collect(),
    };
    let cues = [
        cue(0.2, 1.0, r"A & B\N{\i1}leaning"),
        cue(3661.5, 3662.0, r"{\an7}late"),
    ];
    assert_eq!(
        webvtt(&cues, Timing::default(), None, Some(900_000)),
        "WEBVTT\nX-TIMESTAMP-MAP=MPEGTS:900000,LOCAL:00:00:00.000\n\n\
         00:00:00.200 --> 00:00:01.000\nA &amp; B\n<i>leaning</i>\n\n\
         01:01:01.500 --> 01:01:02.000 line:0 position:5% align:left\nlate\n\n"
    );
    assert_eq!(
        webvtt(&cues, Timing::default(), Some((1.0, 2.0)), None),
        "WEBVTT\n\n"
    );
    assert_eq!(
        webvtt(&cues, Timing::default(), Some((0.5, 1.5)), None),
        "WEBVTT\n\n00:00:00.200 --> 00:00:01.000\nA &amp; B\n<i>leaning</i>\n\n"
    );
    assert_eq!(
        srt(&cues, Timing::default()),
        "1\n00:00:00,200 --> 00:00:01,000\nA & B\n<i>leaning</i>\n\n\
         2\n01:01:01,500 --> 01:01:02,000\nlate\n\n"
    );
}

const HEADER: &str = "[Script Info]
ScriptType: v4.00+
PlayResX: 1920
PlayResY: 1080

[V4+ Styles]
Format: Name, Fontname, Fontsize, Alignment, MarginV
Style: Default,Arial,48,2,20
Style: Sign,Arial,48, 8 ,20
Style: Odd,Arial,48,12,20

[Events]
Format: Layer, Start, End, Style, Text
";

#[test]
fn an_ass_files_lines_go_where_their_styles_or_tags_put_them() {
    let lines = [
        ("Sign", "Hi", TOP),
        ("*Sign", "Hi", TOP),
        // An unknown style is the default.
        ("Nobody", "Hi", BOTTOM),
        ("Default", r"{\an7}Hi", TOP_LEFT),
        ("Sign", r"{\an2}Hi", BOTTOM),
        // SSA's, and the first of them.
        ("Default", r"{\a5}Hi{\an6}", TOP_LEFT),
        ("Default", r"{\an6\an7}Hi", MIDDLE_RIGHT),
        // Colours and fades aren't alignments.
        ("Sign", r"{\alpha&H80&}Hi", TOP),
        ("Default", r"{\a5\alpha&H80&}Hi", TOP_LEFT),
        // Where it's put, on the header's picture, over any alignment.
        ("Default", r"{\an2\pos(1800,500)}Hi", MIDDLE_RIGHT),
        ("Default", r"{\move(100,50,900,1000)}Hi", TOP_LEFT),
        ("Default", r"{\pos(100,50)}{\pos(1800,500)}Hi", TOP_LEFT),
        ("Default", r"{\an9}{\an1}Hi", TOP_RIGHT),
        ("Default", r"{\pos(100,540)}Aside", MIDDLE_LEFT),
    ];
    let mut ass = HEADER.to_owned();
    for (second, (style, text, _)) in lines.iter().enumerate() {
        ass.push_str(&format!(
            "Dialogue: 0,0:00:{second:02}.00,0:00:{second:02}.50,{style},{text}\n"
        ));
    }
    let cues = cues_of(written("ass-placement", "styled.ass", &ass));
    let placements: Vec<_> = cues.iter().map(placed).collect();
    let expected: Vec<_> = lines.iter().map(|(_, _, placed)| *placed).collect();
    assert_eq!(placements, expected, "{cues:?}");
    assert_eq!(spans(&cues[0]), [span("Hi", false, false)]);
    // Kept without what their script draws them with.
    let texts = || cues.iter().flat_map(|cue| &cue.texts);
    assert!(texts().all(|text| text.styled.is_none() && text.timed.is_none()));

    // SSA's alignment.
    let ssa = "[Script Info]\nScriptType: v4.00\n\n[V4 Styles]\nFormat: Name, Alignment\n\
               Style: Up, 6\n\n[Events]\nFormat: Marked, Start, End, Style, Text\n\
               Dialogue: Marked=0,0:00:00.00,0:00:01.00,Up,Hi\n";
    let cues = cues_of(written("ass-placement", "legacy.ssa", ssa));
    assert_eq!(cues.iter().map(placed).collect::<Vec<_>>(), [TOP]);
}

/// A subtitle file, `name` in a folder of the test's own.
fn written(test: &str, name: &str, text: impl AsRef<[u8]>) -> std::path::PathBuf {
    let folder = std::env::temp_dir()
        .join("plays-stream-server-tests")
        .join(test);
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    std::fs::write(&path, text).unwrap();
    path
}

/// A cast's subtitle file, and a track of its media, are opened as the
/// cast's media is: what opens it opens them, and what it can't open
/// isn't read.
#[test]
fn a_subtitle_file_is_opened_as_its_media_is() {
    let path = written(
        "opened",
        "opened.srt",
        "1\n00:00:01,000 --> 00:00:02,000\nHi\n",
    );
    let subtitles = SubtitleSource::File {
        path: path.clone(),
        stream: 0,
        encoding: None,
        class: None,
    };
    let media = Source::File(std::path::PathBuf::from("unused.mp4"));
    let stop = || Arc::new(AtomicBool::new(false));
    let (opener, opened) = crate::tests::noting(None);
    let cues = read(&subtitles, (&media, &opener), stop(), None, None).unwrap();
    assert_eq!(cues.len(), 1);
    assert_eq!(
        *network::lock(&opened),
        [(path.display().to_string(), false)]
    );
    let (refusing, _) = crate::tests::noting(Some("refused"));
    let refused = read(&subtitles, (&media, &refusing), stop(), None, None).map(|_| ());
    assert!(matches!(refused, Err(Error::Source(why)) if why.ends_with(": refused")));
    // A track of the media's own, read from the media as it's opened.
    let media = Source::File(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/clip-subs.mkv"),
    );
    let (opener, opened) = crate::tests::noting(None);
    let cues = read(
        &SubtitleSource::Track(2),
        (&media, &opener),
        stop(),
        None,
        None,
    )
    .unwrap();
    assert!(!cues.is_empty());
    assert_eq!(*network::lock(&opened), [(media.location(), false)]);
}

fn cues_of(path: std::path::PathBuf) -> Vec<Cue> {
    cues_of_class(path, None)
}

/// The cues of a file, of a SAMI file's `class` alone if it's given one.
fn cues_of_class(path: std::path::PathBuf, class: Option<&str>) -> Vec<Cue> {
    cues_in((path, 0), class)
}

/// The cues of `stream` of a file, of a SAMI file's `class` alone if it's
/// given one.
fn cues_in((path, stream): (std::path::PathBuf, usize), class: Option<&str>) -> Vec<Cue> {
    let subtitles = SubtitleSource::File {
        path,
        stream,
        encoding: None,
        class: class.map(str::to_owned),
    };
    let media = Source::File(std::path::PathBuf::from("unused.mp4"));
    read(
        &subtitles,
        (&media, &Default::default()),
        Arc::new(AtomicBool::new(false)),
        None,
        None,
    )
    .unwrap()
}

/// A TTML file longer than subtitle files are isn't read for a cast,
/// said why.
#[test]
fn a_ttml_file_longer_than_subtitles_are_isnt_read() {
    let ttml = "<tt xmlns=\"http://www.w3.org/ns/ttml\"><body><div>\
                <p begin=\"1s\" end=\"2s\">Hi</p></div></body></tt>";
    let path = written("ttml-too-long", "long.ttml", ttml);
    assert_eq!(cues_of(path.clone()).len(), 1, "one no longer is read");
    // Written no further, as a file of nothing but its length.
    let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_len(subtitles::file::MAX_BYTES + 1).unwrap();
    drop(file);
    let subtitles = SubtitleSource::File {
        path: path.clone(),
        stream: 0,
        encoding: None,
        class: None,
    };
    let media = Source::File(std::path::PathBuf::from("unused.mp4"));
    let stop = Arc::new(AtomicBool::new(false));
    let refused = read(&subtitles, (&media, &Default::default()), stop, None, None).unwrap_err();
    assert!(
        matches!(&refused, Error::Source(why) if why.ends_with("it's longer than 64 MB")),
        "{refused:?}"
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_text_files_line_of_no_length_is_cast_as_nothing_a_matroska_blocks_a_while() {
    let srt = "1\n00:00:01,000 --> 00:00:01,000\nNothing\n\n\
               2\n00:00:02,000 --> 00:00:03,000\nHello\n";
    let srt = written("no-length", "s.srt", srt);
    let shown = |cues: &[Cue]| -> Vec<(f64, f64, String)> {
        let text = |cue: &Cue| cue.texts[0].text.clone();
        cues.iter()
            .map(|cue| (cue.start, cue.end, text(cue)))
            .collect()
    };
    assert_eq!(shown(&cues_of(srt.clone())), [(2.0, 3.0, "Hello".into())]);
    // A Matroska block of no length shows a while.
    let mks = srt.with_file_name("s.mks");
    let made = crate::testing::ffmpeg()
        .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(&srt)
        .args(["-c:s", "copy", "-f", "matroska"])
        .arg(&mks)
        .status()
        .expect("ffmpeg makes the test's Matroska");
    assert!(made.success());
    assert_eq!(
        shown(&cues_of(mks)),
        [(1.0, 5.0, "Nothing".into()), (2.0, 3.0, "Hello".into())]
    );
}

/// Read on a thread of their own, the cues are had as soon as they're
/// read, not once a wait for them is over: here, from a file read only
/// once they're waited for.
#[test]
fn has_the_cues_it_reads_as_soon_as_theyre_read() {
    let ttml = "<tt xmlns=\"http://www.w3.org/ns/ttml\"><body><div>\
                <p begin=\"00:00:01.000\" end=\"00:00:02.000\">Late</p>\
                </div></body></tt>";
    let subtitles = SubtitleSource::File {
        path: written("read-late", "late.ttml", ttml),
        stream: 0,
        encoding: None,
        class: None,
    };
    let media = Source::File(fixture("clip.mp4"));
    let stop = Arc::new(AtomicBool::new(false));
    // Read once the test lets it, as from a share that answers late.
    let (let_go, held) = std::sync::mpsc::channel::<()>();
    // Its time never passing: had once the wait is over, this would wait
    // on.
    let reading = Reading::timed_by(
        move |reading| {
            held.recv().ok();
            read(
                &subtitles,
                (&media, &Default::default()),
                stop,
                None,
                Some(reading),
            )
        },
        Clock::stepped(Instant::now()),
    );
    let letting = std::thread::spawn({
        let reading = Arc::clone(&reading);
        move || {
            // Let go once they're waited for.
            reading.waited(1);
            let_go.send(()).unwrap();
        }
    });
    let cues = reading.cues().unwrap();
    assert_eq!(cues.len(), 1);
    assert!(reading.waits() >= 1, "read before they were waited for");
    letting.join().unwrap();
}

#[test]
fn keeps_a_scripts_lines_as_it_draws_them_with_its_files_fonts_where_theyre_drawn() {
    let script = "[Script Info]\nScriptType: v4.00+\n\n[Events]\n\
                  Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n\
                  Dialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,{\\pos(10,20)\\p1}m 0 0 l 4 0 4 4{\\p0}Hi\n";
    let ass = written("drawn", "drawn.ass", script);
    let font = written("drawn", "own.ttf", "own");
    let mks = ass.with_file_name("drawn.mks");
    let made = crate::testing::ffmpeg()
        .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(&ass)
        .arg("-attach")
        .arg(&font)
        .args([
            "-metadata:s:t",
            "mimetype=font/ttf",
            "-c",
            "copy",
            "-f",
            "matroska",
        ])
        .arg(&mks)
        .status()
        .expect("ffmpeg makes the test's Matroska");
    assert!(made.success());
    let subtitles = SubtitleSource::File {
        path: mks,
        stream: 0,
        encoding: None,
        class: None,
    };
    let media = Source::File(std::path::PathBuf::from("unused.mp4"));
    let read = |drawn: Option<&dyn FontLoader>| {
        read(
            &subtitles,
            (&media, &Default::default()),
            Arc::new(AtomicBool::new(false)),
            drawn,
            None,
        )
        .unwrap()
    };
    let (loader, loaded) = mpsc::channel();
    let drawn = read(Some(&loader));
    let styled = drawn[0].texts[0].styled.as_ref().unwrap();
    assert_eq!(styled.position, Some((10.0, 20.0)));
    assert_eq!(styled.drawings.len(), 1);
    assert!(styled.fonts.is_some());
    assert_eq!(loaded.try_iter().collect::<Vec<_>>(), [[b"own".to_vec()]]);
    // Written, as it reads without its script.
    let cast = read(None);
    assert_eq!(loaded.try_iter().count(), 0);
    assert!(cast[0].texts[0].styled.is_none());
    assert_eq!(cast[0].texts[0].text, "Hi");
}

#[test]
fn an_srt_cue_goes_where_its_tag_puts_it() {
    let srt = "1\n00:00:00,200 --> 00:00:01,000\n{\\an8}Up\n\n\
               2\n00:00:01,200 --> 00:00:01,900\nDown\n\n";
    let cues = cues_of(written("srt-placement", "tagged.srt", srt));
    let placements: Vec<_> = cues.iter().map(placed).collect();
    assert_eq!(placements, [TOP, BOTTOM]);
    assert_eq!(spans(&cues[0]), [span("Up", false, false)]);
}

#[test]
fn an_srt_cues_markup_and_coordinates_are_read_as_theyre_written() {
    let srt = "1\n00:00:00,200 --> 00:00:01,000\n{\\an7}{\\i1}Tom &amp; Jerry{\\i0} &lt;3\n\n\
               2\n00:00:01,200 --> 00:00:01,900 X1:600 X2:700 Y1:200 Y2:280\nAside\n\n";
    let cues = cues_of(written("srt-markup", "marked.srt", srt));
    let placements: Vec<_> = cues.iter().map(placed).collect();
    assert_eq!(placements, [TOP_LEFT, MIDDLE_RIGHT]);
    assert_eq!(
        spans(&cues[0]),
        [span("Tom & Jerry", true, false), span(" <3", false, false)]
    );
}

#[test]
fn a_sami_files_class_shows_till_its_next_sync() {
    let sami = "<SAMI>\n<HEAD>\n<STYLE TYPE=\"text/css\">\n<!--\n\
                .KRCC { Name: Korean; lang: ko-KR; }\n\
                .ENCC { Name: English; lang: en-US; }\n\
                -->\n</STYLE>\n</HEAD>\n<BODY>\n\
                <SYNC Start=1000><P Class=KRCC>안녕<P Class=ENCC>{\\an8}<i>Hello</i>\n\
                <SYNC Start=2000><P Class=ENCC>&nbsp;\n\
                <SYNC Start=3000><P Class=KRCC>&nbsp;<P Class=ENCC>Bye\n\
                </BODY>\n</SAMI>\n";
    let path = written("sami-classes", "classes.smi", sami);
    let timed = |class| {
        cues_of_class(path.clone(), class)
            .into_iter()
            .map(|cue| (cue.start, cue.end, spans(&cue), placed(&cue)))
            .collect::<Vec<_>>()
    };
    let plain = |text| vec![span(text, false, false)];
    assert_eq!(timed(Some("KRCC")), [(1.0, 3.0, plain("안녕"), BOTTOM)]);
    // The last for as long as cues of unknown length show.
    assert_eq!(
        timed(Some("ENCC")),
        [
            (1.0, 2.0, vec![span("Hello", true, false)], TOP),
            (3.0, 3.0 + UNKNOWN_LENGTH, plain("Bye"), BOTTOM),
        ]
    );
    // All of them, as FFmpeg joins them, a SYNC any of which clears
    // clearing.
    assert_eq!(
        timed(None),
        [(
            1.0,
            2.0,
            vec![span("안녕", false, false), span("\nHello", true, false)],
            TOP
        )]
    );
}

#[test]
fn a_webvtt_cue_goes_in_the_box_its_settings_give() {
    let vtt = "WEBVTT\n\n\
               00:00.200 --> 00:01.000 line:12 position:10%,line-left size:50% align:start\nUp\n\n\
               00:01.200 --> 00:01.900 line:auto\nDown\n\n";
    let cues = cues_of(written("vtt-placement", "placed.vtt", vtt));
    let boxes: Vec<_> = cues.iter().map(|cue| cue.texts[0].cue_box).collect();
    assert_eq!(
        boxes,
        [
            CueBox::parse("line:12 position:10%,line-left size:50% align:start"),
            CueBox::parse("line:auto"),
        ]
    );
    assert_eq!(
        webvtt(&cues, Timing::default(), None, None),
        "WEBVTT\n\n\
         00:00:00.200 --> 00:00:01.000 line:12 position:10%,line-left size:50% align:left\nUp\n\n\
         00:00:01.200 --> 00:00:01.900\nDown\n\n"
    );
}

#[test]
fn a_webvtt_cues_words_are_read_as_the_player_reads_them() {
    let vtt = "WEBVTT\n\n\
               00:00.200 --> 00:01.000\n<c.yellow><b>Hi</b></c> <v Bo>there</v>\n\n\
               00:01.200 --> 00:01.900\n<ruby>漢字<rt>かんじ</rt></ruby> &amp; <i.red>you</i>\n\n";
    let cues = cues_of(written("vtt-classes", "classes.vtt", vtt));
    assert_eq!(
        cues.iter().map(spans).collect::<Vec<_>>(),
        [
            vec![span("Hi", false, true), span(" there", false, false)],
            vec![
                span("漢字(かんじ) & ", false, false),
                span("you", true, false)
            ],
        ]
    );
    assert_eq!(
        webvtt(&cues, Timing::default(), None, None),
        "WEBVTT\n\n\
         00:00:00.200 --> 00:00:01.000\n<b>Hi</b> there\n\n\
         00:00:01.200 --> 00:00:01.900\n漢字(かんじ) &amp; <i>you</i>\n\n"
    );
}

#[test]
fn a_webvtt_files_style_blocks_style_its_cues_words() {
    let vtt = "WEBVTT\n\n\
               STYLE\n::cue(.loud) { font-weight: bold }\n::cue(#calm) { font-style: italic }\n\n\
               00:00.200 --> 00:01.000\n<c.loud>Hi</c> there\n\n\
               calm\n00:01.200 --> 00:01.900\nBye\n\n";
    let cues = cues_of(written("vtt-styles", "styled.vtt", vtt));
    assert_eq!(
        webvtt(&cues, Timing::default(), None, None),
        "WEBVTT\n\n\
         00:00:00.200 --> 00:00:01.000\n<b>Hi</b> there\n\n\
         00:00:01.200 --> 00:00:01.900\n<i>Bye</i>\n\n"
    );
}

#[test]
fn a_webvtt_file_of_no_blank_lines_is_cast_as_the_player_reads_it() {
    let vtt = "WEBVTT\nNOTE\na note\nSTYLE\n::cue(b) { font-style: italic }\n\
               00:00.200 --> 00:01.000\n<b>Hi</b> there\n\
               00:00.200 --> 00:00.900\nand\n00:01.200 --> 00:01.900\nBye";
    let cues = cues_of(written("vtt-no-blank-lines", "unspaced.vtt", vtt));
    assert_eq!(
        webvtt(&cues, Timing::default(), None, None),
        "WEBVTT\n\n\
         00:00:00.200 --> 00:00:01.000\n<b><i>Hi</i></b> there\n\n\
         00:00:00.200 --> 00:00:00.900\nand\n\n\
         00:00:01.200 --> 00:00:01.900\nBye\n\n"
    );
}

#[test]
fn a_webvtt_cue_in_a_region_is_cast_at_the_regions_bottom() {
    let vtt = "WEBVTT\n\n\
               REGION\nid:low width:40% lines:2 viewportanchor:10%,90%\n\n\
               00:00.200 --> 00:01.000 region:low\nHi\n\n";
    let cues = cues_of(written("vtt-regions", "regions.vtt", vtt));
    assert_eq!(
        webvtt(&cues, Timing::default(), None, None),
        "WEBVTT\n\n\
         00:00:00.200 --> 00:00:01.000 line:90%,end position:10%,line-left size:40%\nHi\n\n"
    );
}

#[test]
fn a_ttml_file_is_read_whole_its_regions_cast_where_they_are() {
    let ttml = "<tt xmlns='http://www.w3.org/ns/ttml' \
                xmlns:tts='http://www.w3.org/ns/ttml#styling'><head><layout>\
                <region xml:id='low' tts:origin='10% 80%' tts:extent='80% 10%' \
                tts:displayAlign='after' tts:textAlign='center'/></layout></head><body>\
                <p begin='0.2s' end='1s' region='low'>Hi<br/>there</p><p begin='2s'>Last</p>\
                </body></tt>";
    let cues = cues_of(written("ttml", "file.TTML", ttml));
    assert_eq!(
        webvtt(&cues, Timing::default(), None, None),
        "WEBVTT\n\n\
         00:00:00.200 --> 00:00:01.000 line:90%,end position:10%,line-left size:80%\n\
         Hi\nthere\n\n\
         00:00:02.000 --> 00:00:06.000\nLast\n\n"
    );
    let not = written("ttml", "not.dfxp", "<html/>");
    let media = Source::File(std::path::PathBuf::from("unused.mp4"));
    let file = SubtitleSource::File {
        path: not,
        stream: 0,
        encoding: None,
        class: None,
    };
    assert!(
        read(
            &file,
            (&media, &Default::default()),
            Arc::new(AtomicBool::new(false)),
            None,
            None
        )
        .is_err()
    );
}

#[test]
fn a_files_stream_is_read_by_its_index() {
    let srt = |text| format!("1\n00:00:01,000 --> 00:00:02,000\n{text}\n");
    let english = written("streams", "en.srt", srt("Hello"));
    let french = written("streams", "fr.srt", srt("Bonjour"));
    let both = english.with_file_name("both.mks");
    let made = crate::testing::ffmpeg()
        .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(&english)
        .arg("-i")
        .arg(&french)
        .args(["-map", "0", "-map", "1", "-c:s", "srt", "-f", "matroska"])
        .arg(&both)
        .status()
        .expect("ffmpeg makes the test's Matroska");
    assert!(made.success());
    let texts = |stream| -> Vec<String> {
        let cues = cues_in((both.clone(), stream), None);
        cues.iter()
            .flat_map(|cue| &cue.texts)
            .map(|text| text.text.clone())
            .collect()
    };
    assert_eq!(texts(0), ["Hello"]);
    assert_eq!(texts(1), ["Bonjour"]);
}

#[test]
fn subtitles_ffmpeg_demuxes_but_cant_decode_are_cast_as_the_crate_reads_them() {
    let header = "WEBVTT\n\nSTYLE\n::cue(#calm) { font-style: italic }\n";
    let calm = [(Some("calm"), Some("line:0"), "Hi")];
    let samples = [(500, &[][..]), (500, &calm), (1000, &[(None, None, "Bye")])];
    let mp4 = written("demuxed", "webvtt.mp4", webvtt_mp4(header, &samples));
    let blocks = [
        (500, 500, "Hi", Some("line:0\ncalm")),
        (1000, 0, "Bye", None),
    ];
    let mkv = written("demuxed", "webvtt.mkv", webvtt_mkv(header, &blocks));
    // Their settings place the first, and their track's header styles it,
    // an MP4's read from its movie, as FFmpeg keeps none. A block of no
    // length shows till the next, or a while.
    let cast = |hi, bye| {
        format!(
            "WEBVTT\n\n00:00:00.500 --> 00:00:01.000 line:0\n{hi}\n\n\
             00:00:01.000 --> 00:00:0{bye}.000\nBye\n\n"
        )
    };
    assert_eq!(
        webvtt(&cues_of(mp4.clone()), Timing::default(), None, None),
        cast("<i>Hi</i>", 2)
    );
    assert_eq!(
        webvtt(&cues_of(mkv.clone()), Timing::default(), None, None),
        cast("<i>Hi</i>", 5)
    );
    // A video's own, timed on it from where it starts.
    let stop = Arc::new(AtomicBool::new(false));
    let own = read(
        &SubtitleSource::Track(0),
        (&Source::File(mkv), &Default::default()),
        stop.clone(),
        None,
        None,
    )
    .unwrap();
    let times: Vec<_> = own.iter().map(|cue| (cue.start, cue.end)).collect();
    assert_eq!(times, [(0.0, 0.5), (0.5, 4.5)]);
    // An MP4's styled by its movie's header too.
    let own = read(
        &SubtitleSource::Track(0),
        (&Source::File(mp4), &Default::default()),
        stop,
        None,
        None,
    )
    .unwrap();
    assert_eq!(
        webvtt(&own, Timing::default(), None, None),
        cast("<i>Hi</i>", 2)
    );
    // TTML's, its second track's alone.
    let srt = |name, text| {
        let cue = format!("1\n00:00:00,500 --> 00:00:01,000\n{text}\n");
        written("demuxed", name, cue)
    };
    let (first, second) = (srt("first.srt", "Hi"), srt("second.srt", "Bye"));
    let ttml = first.with_file_name("ttml.mp4");
    let made = crate::testing::ffmpeg()
        .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(&first)
        .arg("-i")
        .arg(&second)
        .args(["-map", "0", "-map", "1", "-c:s", "ttml"])
        .arg(&ttml)
        .status()
        .expect("ffmpeg makes the test's MP4");
    assert!(made.success());
    assert_eq!(
        webvtt(&cues_in((ttml, 1), None), Timing::default(), None, None),
        "WEBVTT\n\n00:00:00.500 --> 00:00:01.000\nBye\n\n"
    );
}

#[test]
fn text_in_an_old_encoding_it_isnt_told_is_read_as_it_looks() {
    // "Привет, как дела?" in Windows-1251, as a video's own track may be.
    let srt = b"1\n00:00:00,200 --> 00:00:01,000\n\
                \xcf\xf0\xe8\xe2\xe5\xf2, \xea\xe0\xea \xe4\xe5\xeb\xe0?\n\n";
    let cues = cues_of(written("old-encoding", "windows-1251.srt", srt));
    let spans: Vec<_> = cues.iter().map(spans).collect();
    assert_eq!(spans, [vec![span("Привет, как дела?", false, false)]]);
}

#[test]
fn a_mov_text_tracks_default_style_places_and_styles_its_cues() {
    let srt = written(
        "mov-text",
        "plain.srt",
        "1\n00:00:00,200 --> 00:00:01,000\nUp\n",
    );
    let mp4 = srt.with_file_name("justified.mp4");
    let made = crate::testing::ffmpeg()
        .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(&srt)
        .args(["-c:s", "mov_text"])
        .arg(&mp4)
        .status()
        .expect("ffmpeg makes the test's MP4");
    assert!(made.success());
    assert_eq!(
        cues_of(mp4.clone()).iter().map(placed).collect::<Vec<_>>(),
        [BOTTOM]
    );
    // Its sample description's justification, across then down, as the
    // top left: after its type, reserved bytes, reference and flags. And
    // its style record's face, after its background, box, start, end and
    // font, as bold and italic.
    let mut bytes = std::fs::read(&mp4).unwrap();
    let at = bytes
        .windows(4)
        .position(|window| window == b"tx3g")
        .unwrap()
        + 16;
    assert_eq!(bytes[at..at + 2], [0x01, 0xFF], "centred, at the bottom");
    assert_eq!(bytes[at + 20], 0, "neither bold nor italic");
    bytes[at..at + 2].copy_from_slice(&[0, 0]);
    bytes[at + 20] = 3;
    std::fs::write(&mp4, bytes).unwrap();
    let cues = cues_of(mp4);
    assert_eq!(cues.iter().map(placed).collect::<Vec<_>>(), [TOP_LEFT]);
    assert_eq!(spans(&cues[0]), [span("Up", true, true)]);
}

#[test]
fn a_mov_text_tracks_karaoke_and_blinking_cast_a_cue_each_time_they_change_it() {
    // "Hi" sung till 250 ms, "now" blinking, styled italic as its record
    // says.
    let krok = [
        &0u32.to_be_bytes()[..],
        &[0, 1],
        &250u32.to_be_bytes(),
        &[0, 0, 0, 2],
    ]
    .concat();
    let styl = [&[0, 1, 0, 0, 0, 2][..], &[0, 1, 2, 18], &[0xFF; 4]].concat();
    let boxes = [
        (b"krok", krok),
        (b"blnk", vec![0, 3, 0, 6]),
        (b"styl", styl),
    ];
    let samples = [(1200, mov_text_sample("Hi now", &boxes))];
    let mp4 = written(
        "mov-text",
        "boxes.mp4",
        mov_text_mp4(&mov_text_entry(0, [1, -1]), &samples),
    );
    assert_eq!(
        webvtt(&cues_of(mp4), Timing::default(), None, None),
        "WEBVTT\n\n\
         00:00:00.000 --> 00:00:00.250\n<i>Hi</i> now\n\n\
         00:00:00.250 --> 00:00:00.500\n<i>Hi</i> now\n\n\
         00:00:00.500 --> 00:00:01.000\n<i>Hi</i>\n\n\
         00:00:01.000 --> 00:00:01.200\n<i>Hi</i> now\n\n"
    );
}

#[test]
fn a_mov_text_tracks_text_box_is_cast_where_it_is_on_the_picture() {
    // A tenth in from each side of the lower half of 640 by 480, its text
    // scrolling up, cast still in its box.
    let text_box = [0i16, 64, 120, 576].map(i16::to_be_bytes).concat();
    let sample = mov_text_sample("Up", &[(b"tbox", text_box)]);
    let entry = mov_text_entry(subtitles::mov_text::SCROLL_IN, [0, 0]);
    let mp4 = written(
        "mov-text",
        "text-box.mp4",
        mov_text_mp4_on(&entry, &[(1000, sample)], ((640, 480), [0, 240, 640, 240])),
    );
    assert_eq!(
        webvtt(&cues_of(mp4), Timing::default(), None, None),
        "WEBVTT\n\n\
         00:00:00.000 --> 00:00:01.000 line:50%,start position:10%,line-left size:80% align:left\n\
         Up\n\n"
    );
}

#[test]
fn a_cue_of_blank_words_is_left_out() {
    let srt = written(
        "blank",
        "blank.srt",
        "1\n00:00:00,000 --> 00:00:01,000\nHi\n\n2\n00:00:01,000 --> 00:00:02,000\n&nbsp;\n",
    );
    let cues = cues_of(srt);
    let words: Vec<_> = cues.iter().map(spans).collect();
    assert_eq!(words, [vec![span("Hi", false, false)]]);
}

#[test]
fn a_caption_shows_from_when_its_shown_till_the_next() {
    // Shown at a second and wiped at three, shown at four, replaced at
    // five and wiped then too, and shown at six and left.
    let (hi, ok, wipe) = ("9420 9470 c849 942f", "9420 9470 4fcb 942f", "942c");
    let scc = format!(
        "Scenarist_SCC V1.0\n\n00:00:01:00\t{hi}\n\n00:00:03:00\t{wipe}\n\n\
         00:00:04:00\t{ok}\n\n00:00:05:00\t{hi}\n\n00:00:05:00\t{wipe}\n\n\
         00:00:06:00\t{ok}\n"
    );
    let cues = cues_of(written("captions", "captions.scc", &scc));
    let timed: Vec<_> = cues
        .iter()
        .map(|cue| (cue.start, cue.end, spans(cue)))
        .collect();
    assert_eq!(
        timed,
        [
            (1.0, 3.0, vec![span("HI", false, false)]),
            (4.0, 5.0, vec![span("OK", false, false)]),
            (6.0, 6.0 + UNKNOWN_LENGTH, vec![span("OK", false, false)])
        ]
    );
}

/// A fixture of Plays' tests.
fn fixture(name: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

#[test]
fn captions_a_videos_packets_carry_show_in_the_order_its_pictures_do() {
    let read_from = |media: std::path::PathBuf, (video, kind)| {
        let subtitles = SubtitleSource::Captions(video, kind);
        read(
            &subtitles,
            (&Source::File(media), &Default::default()),
            Arc::new(AtomicBool::new(false)),
            None,
            None,
        )
    };
    // In milliseconds.
    let timed = |cues: Vec<Cue>| -> Vec<_> {
        let ms = |time: f64| (time * 1000.0).round() as i64;
        cues.into_iter()
            .map(|cue| (ms(cue.start), ms(cue.end), spans(&cue)))
            .collect()
    };
    // Shown at its 14th picture, 0.52 s in, whose packet comes before
    // those of the two showing before it, which load it, and wiped at its
    // 26th; and shown at its last, given at its end, till the next.
    let shown = [
        (520, 1000, vec![span("HI", false, false)]),
        (1960, 5960, vec![span("OK", false, false)]),
    ];
    assert_eq!(
        timed(read_from(fixture("clip-eia608.mp4"), (0, Kind::Cea608)).unwrap()),
        shown
    );
    // Timed from where the media starts.
    let later = written("captions", "later.mkv", b"");
    let made = crate::testing::ffmpeg()
        .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(fixture("clip-eia608.mp4"))
        .args(["-c", "copy", "-output_ts_offset", "2"])
        .arg(&later)
        .status()
        .expect("ffmpeg makes the test's Matroska");
    assert!(made.success());
    assert_eq!(
        timed(read_from(later.clone(), (0, Kind::Cea608)).unwrap()),
        shown
    );
    // 708's, its windows shown as they're written, till they change.
    let written = [
        (520, 1000, vec![span("Hello", false, false)]),
        (1960, 5960, vec![span("Bye", false, false)]),
    ];
    for media in [fixture("clip-eia608.mp4"), later] {
        assert_eq!(timed(read_from(media, (0, Kind::Cea708)).unwrap()), written);
    }
    assert_eq!(
        read_from(fixture("clip.mp4"), (0, Kind::Cea708)).unwrap(),
        []
    );
    // None, where none are carried, or can be.
    assert_eq!(
        read_from(fixture("clip.mp4"), (0, Kind::Cea608)).unwrap(),
        []
    );
    for stream in [1, 2] {
        assert!(matches!(
            read_from(fixture("clip.mp4"), (stream, Kind::Cea608)),
            Err(Error::Unsupported(_))
        ));
    }
}

#[test]
fn delays_cues_keeping_them_from_before_the_start() {
    let cue = |start, end| Cue {
        start,
        end,
        texts: Vec::new(),
    };
    let cues = [cue(1.0, 3.0), cue(5.0, 6.0)];
    let times = |delay| -> Vec<(f64, f64)> {
        let timing = Timing { delay, speed: 1.0 };
        timing.times(&cues).map(|(_, times)| times).collect()
    };
    assert_eq!(times(1.5), [(2.5, 4.5), (6.5, 7.5)]);
    // One that would start before the media does shows from its start;
    // one that would end by then is gone.
    assert_eq!(times(-2.0), [(0.0, 1.0), (3.0, 4.0)]);
    assert_eq!(times(-3.0), [(2.0, 3.0)]);
}

#[test]
fn times_cues_at_their_speed_then_their_delay() {
    let cue = |start, end| Cue {
        start,
        end,
        texts: Vec::new(),
    };
    let cues = [cue(1.0, 3.0), cue(5.0, 6.0)];
    let times = |delay, speed| -> Vec<(f64, f64)> {
        let timing = Timing { delay, speed };
        timing.times(&cues).map(|(_, times)| times).collect()
    };
    assert_eq!(times(0.0, 1.25), [(1.25, 3.75), (6.25, 7.5)]);
    assert_eq!(times(-1.0, 0.5), [(0.0, 0.5), (1.5, 2.0)]);
    // Sped up to before the start, it's gone.
    assert_eq!(times(-3.75, 1.25), [(2.5, 3.75)]);
}

#[test]
fn an_ass_files_drawings_are_left_out_of_a_cast() {
    let ass = format!(
        "{HEADER}Dialogue: 0,0:00:00.00,0:00:00.50,Default,{{\\p1}}m 0 0 l 8 0 8 8{{\\p0}}Hi\n\
         Dialogue: 0,0:00:01.00,0:00:01.50,Default,{{\\p1}}m 0 0 l 8 0 8 8\n"
    );
    let cues = cues_of(written("ass-drawings", "drawn.ass", &ass));
    let texts: Vec<&str> = cues
        .iter()
        .flat_map(|cue| &cue.texts)
        .map(|text| text.text.as_str())
        .collect();
    assert_eq!(texts, ["Hi"]);
}

/// Its time never passing, what waits fails only as the reading does.
#[test]
fn reading_that_panics_fails_what_waits_on_it_at_once() {
    let reading = Reading::timed_by(|_| panic!("made to panic"), stepped());
    let err = reading.cues().unwrap_err();
    assert!(err.ends_with("made to panic"), "{err}");
}

/// A clock that stands still till it's stepped.
fn stepped() -> Clock {
    Clock::stepped(Instant::now())
}

/// What `reading` has read once it's waited `wait` by its clock for cues
/// to `time` (whole, if `whole`), as far as they aren't read: woken half
/// way, it waits on.
fn read_after(reading: &Reading, time: f64, whole: bool, wait: Duration) -> SoFar {
    let before = reading.waits();
    std::thread::scope(|scope| {
        let read = scope.spawn(|| reading.read_to(time, whole, wait).unwrap());
        reading.waited(before + 1);
        reading.step(wait / 2);
        reading.waited(before + 2);
        assert!(!read.is_finished(), "had before the wait is over");
        reading.step(wait / 2);
        read.join().unwrap()
    })
}

/// A cue's words.
fn words(text: &str) -> Vec<Text> {
    vec![parse_plain(text).unwrap()]
}

fn starts(cues: &[Cue]) -> Vec<f64> {
    cues.iter().map(|cue| cue.start).collect()
}

/// How long a test waits for what isn't coming, by a clock it steps.
const BRIEFLY: Duration = Duration::from_millis(150);

/// Its time never passing: had once the wait is over, the cues read so
/// far would be waited for on.
#[test]
fn cues_are_handed_on_as_theyre_read_not_once_all_are() {
    let (go, held) = std::sync::mpsc::channel::<()>();
    let reading = Reading::timed_by(
        move |reading| {
            let mut gathered = Gathered::handing_on(Some(reading));
            gathered.take((1.0, Some(2.0), words("One")));
            gathered.passed(10.0);
            held.recv().unwrap();
            gathered.take((20.0, Some(21.0), words("Two")));
            Ok(gathered.cues())
        },
        stepped(),
    );
    let read = reading.read_past(5.0).unwrap();
    assert_eq!(starts(&read.cues), [1.0]);
    assert!(read.to >= 5.0 && read.to < 20.0, "{read:?}");
    // Not yet read as far: what is, once the wait's over.
    let short = read_after(&reading, 15.0, true, BRIEFLY);
    assert!(short.to < 15.0, "{short:?}");
    assert_eq!(starts(&short.cues), [1.0]);
    go.send(()).unwrap();
    assert_eq!(starts(&reading.cues().unwrap()), [1.0, 20.0]);
}

#[test]
fn a_cue_shown_till_the_next_is_known_whole_once_the_next_is_read() {
    let (go, held) = std::sync::mpsc::channel::<()>();
    let reading = Reading::timed_by(
        move |reading| {
            let mut gathered = Gathered::handing_on(Some(reading));
            gathered.take((1.0, None, words("Shown")));
            gathered.passed(10.0);
            held.recv().unwrap();
            // Cleared.
            gathered.take((12.0, None, Vec::new()));
            held.recv().unwrap();
            Ok(gathered.cues())
        },
        stepped(),
    );
    // Read past 5, shown from 1 on, as far as it's known.
    let read = reading.read_to(5.0, false, WAIT).unwrap();
    assert!(read.to >= 5.0);
    assert_eq!(read.showing.as_ref().map(|cue| cue.start), Some(1.0));
    assert!(read.cues.is_empty());
    // Not whole, its end unknown.
    let whole = read_after(&reading, 5.0, true, BRIEFLY);
    assert_eq!(whole.whole_to(), 1.0);
    go.send(()).unwrap();
    let whole = reading.read_past(5.0).unwrap();
    assert_eq!(starts(&whole.cues), [1.0]);
    assert_eq!(whole.cues[0].end, 12.0);
    assert!(whole.showing.is_none() && whole.to < f64::INFINITY);
    go.send(()).unwrap();
    reading.cues().unwrap();
}

#[test]
fn reading_that_fails_partway_fails_what_waits_past_what_it_read() {
    let reading = Reading::read_by(|reading| {
        let mut gathered = Gathered::handing_on(Some(reading));
        gathered.take((1.0, Some(2.0), words("One")));
        Err(crate::Error::Source("the file went away".into()))
    });
    let err = reading.read_past(5.0).unwrap_err();
    assert_eq!(err, "the file went away");
    assert!(reading.cues().is_err());
}
