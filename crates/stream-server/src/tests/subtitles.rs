use super::*;

use std::sync::atomic::AtomicBool;

const TOP_LEFT: Placement = Placement {
    vertical: Vertical::Top,
    horizontal: Horizontal::Left,
};
const MIDDLE_RIGHT: Placement = Placement {
    vertical: Vertical::Middle,
    horizontal: Horizontal::Right,
};
const TOP: Placement = Placement {
    vertical: Vertical::Top,
    horizontal: Horizontal::Center,
};

fn span(text: &str, italic: bool, bold: bool) -> Span {
    Span {
        text: text.into(),
        italic,
        bold,
    }
}

#[test]
fn reads_ass_styles_and_breaks() {
    assert_eq!(
        from_ass(r"{\i1}Hello{\i0}\Nworld\hagain"),
        vec![
            span("Hello", true, false),
            span("\nworld\u{a0}again", false, false)
        ]
    );
    assert_eq!(
        from_ass(r"{\b1\i1}both{\r}plain"),
        vec![span("both", true, true), span("plain", false, false)]
    );
    assert_eq!(
        from_ass(r"{\p1}m 0 0 l 10 10{\p0}text"),
        vec![span("text", false, false)]
    );
    assert_eq!(dialogue_text("0,0,Default,,0,0,0,,Hi, there"), "Hi, there");
    // A brace as FFmpeg writes one, and its other.
    assert_eq!(from_ass(r"a\{{}b\}c"), vec![span("a{b}c", false, false)]);
}

#[test]
fn writes_webvtt_and_srt() {
    let cues = vec![
        Cue {
            start: 0.2,
            end: 1.0,
            spans: vec![span("A & B", false, false), span("\nleaning", true, false)],
            placement: Placement::default(),
            cue_box: None,
        },
        Cue {
            start: 3661.5,
            end: 3662.0,
            spans: vec![span("late", false, false)],
            placement: TOP_LEFT,
            cue_box: None,
        },
        Cue {
            start: 3663.0,
            end: 3664.0,
            spans: vec![span("aside", false, false)],
            placement: MIDDLE_RIGHT,
            cue_box: None,
        },
    ];
    assert_eq!(
        webvtt(&cues, None, Some(900_000)),
        "WEBVTT\nX-TIMESTAMP-MAP=MPEGTS:900000,LOCAL:00:00:00.000\n\n\
             00:00:00.200 --> 00:00:01.000\nA &amp; B\n<i>leaning</i>\n\n\
             01:01:01.500 --> 01:01:02.000 line:0 position:5% align:left\nlate\n\n\
             01:01:03.000 --> 01:01:04.000 line:50%,center position:95% align:right\naside\n\n"
    );
    assert_eq!(webvtt(&cues, Some((1.0, 2.0)), None), "WEBVTT\n\n");
    assert_eq!(
        srt(&cues),
        "1\n00:00:00,200 --> 00:00:01,000\nA & B\n<i>leaning</i>\n\n\
             2\n01:01:01,500 --> 01:01:02,000\nlate\n\n\
             3\n01:01:03,000 --> 01:01:04,000\naside\n\n"
    );
}

#[test]
fn tidies_blank_lines_and_ends() {
    assert_eq!(
        tidy(vec![
            span(" one\r\n\r\n", false, false),
            span("two \n", true, false)
        ]),
        vec![span("one\n", false, false), span("two", true, false)]
    );
}

#[test]
fn places_cues_as_ass_and_ssa_align_them() {
    let at = |vertical, horizontal| Placement {
        vertical,
        horizontal,
    };
    use Horizontal::{Center, Left, Right};
    use Vertical::{Bottom, Middle, Top};
    let numpad = [
        at(Bottom, Left),
        at(Bottom, Center),
        at(Bottom, Right),
        at(Middle, Left),
        at(Middle, Center),
        at(Middle, Right),
        at(Top, Left),
        at(Top, Center),
        at(Top, Right),
    ];
    for (alignment, placement) in (1..).zip(numpad) {
        assert_eq!(Placement::numpad(alignment), Some(placement), "{alignment}");
    }
    assert_eq!(Placement::numpad(0), None);
    assert_eq!(Placement::numpad(10), None);
    let legacy = [
        (1, at(Bottom, Left)),
        (2, at(Bottom, Center)),
        (3, at(Bottom, Right)),
        (5, at(Top, Left)),
        (6, at(Top, Center)),
        (7, at(Top, Right)),
        (9, at(Middle, Left)),
        (10, at(Middle, Center)),
        (11, at(Middle, Right)),
    ];
    for (alignment, placement) in legacy {
        assert_eq!(Placement::legacy(alignment), Some(placement), "{alignment}");
    }
    for alignment in [0, 4, 8, 12, 13] {
        assert_eq!(Placement::legacy(alignment), None, "{alignment}");
    }
    let size = (300.0, 300.0);
    assert_eq!(Placement::at(0.0, 0.0, size), at(Top, Left));
    assert_eq!(Placement::at(150.0, 99.0, size), at(Top, Center));
    assert_eq!(Placement::at(150.0, 100.0, size), at(Middle, Center));
    assert_eq!(Placement::at(200.0, 200.0, size), at(Bottom, Right));
    assert_eq!(Placement::at(-10.0, 900.0, size), at(Bottom, Left));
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
fn reads_where_a_headers_styles_go_and_the_size_of_its_picture() {
    let styles = Styles::of(HEADER);
    assert_eq!(styles.size, (1920.0, 1080.0));
    assert_eq!(styles.placements.len(), 2, "{styles:?}");
    assert_eq!(styles.placements["Default"], Placement::default());
    assert_eq!(styles.placements["Sign"], TOP);

    // SSA's alignment, and the size players take when it isn't given.
    let ssa = "[V4 Styles]\nFormat: Name, Alignment\nStyle: Up, 6\n";
    let styles = Styles::of(ssa);
    assert_eq!(styles.placements["Up"], TOP);
    assert_eq!(styles.size, (384.0, 288.0));
    assert_eq!(Styles::of("PlayResX: 640").size, (640.0, 480.0));
    assert_eq!(Styles::of("PlayResY: 720").size, (960.0, 720.0));
    assert_eq!(Styles::of("PlayResX: 0\nPlayResY: 0").size, (384.0, 288.0));

    // Styles before the format of them, or without an alignment, say nothing.
    let unformatted = "[V4+ Styles]\nStyle: Sign,Arial,48,8,20\n";
    assert!(Styles::of(unformatted).placements.is_empty());
    let no_alignment = "[V4+ Styles]\nFormat: Name, Fontname\nStyle: Sign,Arial\n";
    assert!(Styles::of(no_alignment).placements.is_empty());
    // A section's format ends with it.
    let after = "[V4+ Styles]\nFormat: Name, Alignment\n[Fonts]\nStyle: Sign, 8\n";
    assert!(Styles::of(after).placements.is_empty());
}

#[test]
fn an_events_tags_place_it_over_its_style() {
    let styles = Styles::of(HEADER);
    let placement = |line: &str| styles.placement(line);
    assert_eq!(placement("0,0,Sign,,0,0,0,,Hi"), TOP);
    assert_eq!(placement("0,0,*Sign,,0,0,0,,Hi"), TOP);
    assert_eq!(
        placement("Dialogue: 0,0:00:00.00,0:00:01.00,Sign,,0,0,0,,Hi"),
        TOP
    );
    // An unknown style is the default.
    assert_eq!(placement("0,0,Nobody,,0,0,0,,Hi"), Placement::default());
    let raised = Styles::of("[V4+ Styles]\nFormat: Name, Alignment\nStyle: Default, 8\n");
    assert_eq!(raised.placement("0,0,Nobody,,0,0,0,,Hi"), TOP);
    assert_eq!(placement(r"0,0,Default,,0,0,0,,{\an7}Hi"), TOP_LEFT);
    assert_eq!(
        placement(r"0,0,Sign,,0,0,0,,{\an2}Hi"),
        Placement::default()
    );
    // SSA's, and the first of them.
    assert_eq!(placement(r"0,0,Default,,0,0,0,,{\a5}Hi{\an6}"), TOP_LEFT);
    assert_eq!(placement(r"0,0,Default,,0,0,0,,{\an6\an7}Hi"), MIDDLE_RIGHT);
    assert_eq!(placement(r"0,0,Default,,0,0,0,,{\a5\a11}Hi"), TOP_LEFT);
    // Colours and fades aren't alignments.
    assert_eq!(placement(r"0,0,Sign,,0,0,0,,{\alpha&H80&\a&H00&}Hi"), TOP);
    assert_eq!(
        placement(r"0,0,Default,,0,0,0,,{\a5\alpha&H80&}Hi"),
        TOP_LEFT
    );
    // Where it's put, on the header's picture, over any alignment.
    assert_eq!(
        placement(r"0,0,Default,,0,0,0,,{\an2\pos(1800,500)}Hi"),
        MIDDLE_RIGHT
    );
    assert_eq!(
        placement(r"0,0,Default,,0,0,0,,{\move(100,50,900,1000)}Hi"),
        TOP_LEFT
    );
    assert_eq!(placement(r"0,0,Sign,,0,0,0,,{\pos(1800, x)}Hi"), TOP);
    assert_eq!(
        placement(r"0,0,Default,,0,0,0,,{\pos(100,50)}{\pos(1800,500)}Hi"),
        TOP_LEFT
    );
    assert_eq!(
        placement(r"0,0,Default,,0,0,0,,{\an9}{\an1}Hi"),
        Placement {
            vertical: Vertical::Top,
            horizontal: Horizontal::Right,
        }
    );
    // An unclosed block says nothing.
    assert_eq!(
        placement(r"0,0,Default,,0,0,0,,{\an8 Hi"),
        Placement::default()
    );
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
    read(&subtitles, &media, Arc::new(AtomicBool::new(false))).unwrap()
}

#[test]
fn an_srt_cue_goes_where_its_tag_puts_it() {
    let srt = "1\n00:00:00,200 --> 00:00:01,000\n{\\an8}Up\n\n\
               2\n00:00:01,200 --> 00:00:01,900\nDown\n\n";
    let cues = cues_of(written("srt-placement", "tagged.srt", srt));
    let placements: Vec<_> = cues.iter().map(|cue| cue.placement).collect();
    assert_eq!(placements, [TOP, Placement::default()]);
    assert_eq!(cues[0].spans, [span("Up", false, false)]);
}

#[test]
fn an_srt_cues_markup_and_coordinates_are_read_as_theyre_written() {
    let srt = "1\n00:00:00,200 --> 00:00:01,000\n{\\an7}{\\i1}Tom &amp; Jerry{\\i0} &lt;3\n\n\
               2\n00:00:01,200 --> 00:00:01,900 X1:600 X2:700 Y1:200 Y2:280\nAside\n\n";
    let cues = cues_of(written("srt-markup", "marked.srt", srt));
    let placements: Vec<_> = cues.iter().map(|cue| cue.placement).collect();
    assert_eq!(placements, [TOP_LEFT, MIDDLE_RIGHT]);
    assert_eq!(
        cues[0].spans,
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
            .map(|cue| (cue.start, cue.end, cue.spans, cue.placement))
            .collect::<Vec<_>>()
    };
    let plain = |text| vec![span(text, false, false)];
    assert_eq!(
        timed(Some("KRCC")),
        [(1.0, 3.0, plain("안녕"), Placement::default())]
    );
    // The last for as long as cues of unknown length show.
    assert_eq!(
        timed(Some("ENCC")),
        [
            (1.0, 2.0, vec![span("Hello", true, false)], TOP),
            (
                3.0,
                3.0 + UNKNOWN_LENGTH,
                plain("Bye"),
                Placement::default()
            ),
        ]
    );
    // All of them, as FFmpeg joins them, a SYNC any of which clears
    // clearing.
    assert_eq!(
        timed(None),
        [(
            1.0,
            2.0,
            vec![span("안녕\n", false, false), span("Hello", true, false)],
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
    let boxes: Vec<_> = cues.iter().map(|cue| cue.cue_box).collect();
    assert_eq!(
        boxes,
        [
            CueBox::of("line:12 position:10%,line-left size:50% align:start"),
            CueBox::of("line:auto"),
        ]
    );
    assert_eq!(
        webvtt(&cues, None, None),
        "WEBVTT\n\n\
         00:00:00.200 --> 00:00:01.000 line:12 position:10%,line-left size:50% align:left\nUp\n\n\
         00:00:01.200 --> 00:00:01.900\nDown\n\n"
    );
}

#[test]
fn a_files_stream_is_read_by_its_index() {
    let srt = |text| format!("1\n00:00:01,000 --> 00:00:02,000\n{text}\n");
    let english = written("streams", "en.srt", srt("Hello"));
    let french = written("streams", "fr.srt", srt("Bonjour"));
    let both = english.with_file_name("both.mks");
    let made = std::process::Command::new("ffmpeg")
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
            .flat_map(|cue| &cue.spans)
            .map(|span| span.text.clone())
            .collect()
    };
    assert_eq!(texts(0), ["Hello"]);
    assert_eq!(texts(1), ["Bonjour"]);
}

#[test]
fn text_in_an_old_encoding_it_isnt_told_is_read_as_it_looks() {
    // "Привет, как дела?" in Windows-1251, as a video's own track may be.
    let srt = b"1\n00:00:00,200 --> 00:00:01,000\n\
                \xcf\xf0\xe8\xe2\xe5\xf2, \xea\xe0\xea \xe4\xe5\xeb\xe0?\n\n";
    let cues = cues_of(written("old-encoding", "windows-1251.srt", srt));
    let spans: Vec<_> = cues.iter().map(|cue| cue.spans.clone()).collect();
    assert_eq!(spans, [vec![span("Привет, как дела?", false, false)]]);
}

#[test]
fn an_ass_cue_goes_where_its_style_or_tags_put_it() {
    let ass = format!(
        "{HEADER}Dialogue: 0,0:00:00.20,0:00:01.00,Sign,Up\n\
         Dialogue: 0,0:00:01.20,0:00:01.90,Default,{{\\pos(100,540)}}Aside\n\
         Dialogue: 0,0:00:02.00,0:00:02.50,Default,Down\n"
    );
    let cues = cues_of(written("ass-placement", "styled.ass", &ass));
    let placements: Vec<_> = cues.iter().map(|cue| cue.placement).collect();
    assert_eq!(
        placements,
        [
            TOP,
            Placement {
                vertical: Vertical::Middle,
                horizontal: Horizontal::Left,
            },
            Placement::default()
        ],
        "{cues:?}"
    );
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
        .map(|cue| (cue.start, cue.end, cue.spans.clone()))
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
    let read_from = |media: std::path::PathBuf, video| {
        let subtitles = SubtitleSource::Captions(video);
        read(
            &subtitles,
            &Source::File(media),
            Arc::new(AtomicBool::new(false)),
        )
    };
    // In milliseconds.
    let timed = |cues: Vec<Cue>| -> Vec<_> {
        let ms = |time: f64| (time * 1000.0).round() as i64;
        cues.into_iter()
            .map(|cue| (ms(cue.start), ms(cue.end), cue.spans))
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
        timed(read_from(fixture("clip-eia608.mp4"), 0).unwrap()),
        shown
    );
    // Timed from where the media starts.
    let later = written("captions", "later.mkv", b"");
    let made = std::process::Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(fixture("clip-eia608.mp4"))
        .args(["-c", "copy", "-output_ts_offset", "2"])
        .arg(&later)
        .status()
        .expect("ffmpeg makes the test's Matroska");
    assert!(made.success());
    assert_eq!(timed(read_from(later, 0).unwrap()), shown);
    // None, where none are carried, or can be.
    assert_eq!(read_from(fixture("clip.mp4"), 0).unwrap(), []);
    for stream in [1, 2] {
        assert!(matches!(
            read_from(fixture("clip.mp4"), stream),
            Err(Error::Unsupported(_))
        ));
    }
}

#[test]
fn delays_cues_keeping_them_from_before_the_start() {
    let cue = |start, end| Cue {
        start,
        end,
        spans: Vec::new(),
        placement: Placement::default(),
        cue_box: None,
    };
    let cues = [cue(1.0, 3.0), cue(5.0, 6.0)];
    let times = |delay| -> Vec<(f64, f64)> {
        delayed(&cues, delay)
            .iter()
            .map(|cue| (cue.start, cue.end))
            .collect()
    };
    assert_eq!(times(1.5), [(2.5, 4.5), (6.5, 7.5)]);
    // One that would start before the media does shows from its start;
    // one that would end by then is gone.
    assert_eq!(times(-2.0), [(0.0, 1.0), (3.0, 4.0)]);
    assert_eq!(times(-3.0), [(2.0, 3.0)]);
}
