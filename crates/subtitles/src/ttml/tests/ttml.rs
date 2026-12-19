use super::*;

const TTML: &str = "xmlns='http://www.w3.org/ns/ttml' \
    xmlns:tts='http://www.w3.org/ns/ttml#styling' \
    xmlns:ttp='http://www.w3.org/ns/ttml#parameter'";

/// The document `<tt {TTML} {root}>{inside}</tt>` holds.
fn read(root: &str, inside: &str) -> Document {
    let document = format!("<tt {TTML} {root}>{inside}</tt>");
    Document::read(document.as_bytes()).expect("TTML")
}

/// What `body` shows, with no head: each cue's times and its texts'
/// words.
fn shown(body: &str) -> Vec<(f64, Option<f64>, Vec<String>)> {
    words(&read("", &format!("<body>{body}</body>")))
}

fn words(document: &Document) -> Vec<(f64, Option<f64>, Vec<String>)> {
    document
        .cues
        .iter()
        .map(|cue| {
            let texts = cue.texts.iter().map(|text| text.text.clone()).collect();
            (cue.start, cue.end, texts)
        })
        .collect()
}

/// A span of `len` bytes, as `look` changes the plain one.
fn span(len: usize, look: impl FnOnce(&mut Span)) -> Span {
    let mut span = Span {
        len,
        ..Span::default()
    };
    look(&mut span);
    span
}

#[test]
fn a_documents_paragraphs_show_as_they_say_in_their_regions() {
    let document = read(
        "xml:lang='en'",
        "<head><styling>\
           <style xml:id='s1' tts:color='yellow' tts:fontStyle='italic'/>\
         </styling><layout>\
           <region xml:id='bottom' tts:origin='10% 80%' tts:extent='80% 10%' \
             tts:displayAlign='after' tts:textAlign='center'/>\
         </layout></head>\
         <body region='bottom'><div>\
           <p begin='00:00:01.000' end='00:00:03.000'>Hello <span style='s1'>world</span></p>\
           <p begin='4s' dur='1s'>Second<br/>line</p>\
         </div></body>",
    );
    assert_eq!(document.language.as_deref(), Some("en"));
    assert_eq!(
        words(&document),
        [
            (1.0, Some(3.0), vec!["Hello world".to_owned()]),
            (4.0, Some(5.0), vec!["Second\nline".to_owned()])
        ]
    );
    let cue_box = CueBox {
        line: Some(Line::Share {
            at: 0.8_f32 + 0.1 * Anchor::End.share(),
            anchor: Anchor::End,
        }),
        across: Some((0.1, 0.8)),
        align: Align::Center,
        region: None,
    };
    assert_eq!(
        document.cues[0].texts,
        [Text {
            text: "Hello world".to_owned(),
            spans: vec![
                span(6, |_| {}),
                span(5, |span| {
                    span.italic = true;
                    span.color = Some(0xFF_FF00);
                })
            ],
            placement: Placement::Bottom,
            align: Align::Center,
            cue_box: Some(cue_box),
            text_box: None,
            styled: None,
            timed: None,
            size: 1.0,
            fonts: Vec::new(),
        }]
    );
    assert_eq!(document.cues[1].texts[0].spans, [span(11, |_| {})]);
}

#[test]
fn only_a_tt_is_ttml() {
    for not in [
        "",
        "words",
        "<html><body/></html>",
        "<tt xmlns='urn:other'/>",
        "</tt>",
        "<ns:tt/>",
    ] {
        assert_eq!(Document::read(not.as_bytes()), None, "{not}");
    }
    for empty in [
        "<tt/>",
        "<?xml version='1.0'?>\n<!-- made --><tt xml:lang=''><body/></tt>",
        "<tt><head/><body><div><p>   </p><p/></div></body></tt>",
    ] {
        assert_eq!(
            Document::read(empty.as_bytes()),
            Some(Document::default()),
            "{empty}"
        );
    }
    assert_eq!(
        read("xml:lang=' en-US '", "").language.as_deref(),
        Some("en-US")
    );
    // Its language alone, as its root says.
    assert_eq!(
        Document::language(b"<!-- a --><tt xml:lang='fr'><body><p>"),
        Some(Some("fr".to_owned()))
    );
    assert_eq!(Document::language(b"<tt/>"), Some(None));
    assert_eq!(Document::language(b"<html/>"), None);
}

#[test]
fn a_file_is_named_ttml_by_its_extension() {
    for named in ["a.ttml", "a.dfxp", "dir/a.en.TTML", "a.Dfxp"] {
        assert!(is_named(Path::new(named)), "{named}");
    }
    for not in ["a.xml", "a.srt", "ttml", "a.ttml.txt", "a."] {
        assert!(!is_named(Path::new(not)), "{not}");
    }
}

#[test]
fn elements_are_timed_within_their_parents_one_after_another_in_a_sequence() {
    let document = read(
        "ttp:tickRate='10'",
        "<body begin='1s'>\
           <div begin='1s' end='10s'>\
             <p begin='1s' end='20s'>clipped</p>\
             <p begin='10t' dur='2s'>ticks</p>\
           </div>\
           <div timeContainer='seq' begin='20s'>\
             <p dur='1s'>one</p>\
             <p begin='1s' dur='1s'>two</p>\
             <p end='2s'>three</p>\
           </div>\
         </body>",
    );
    let line = |words: &str| vec![words.to_owned()];
    assert_eq!(
        words(&document),
        [
            (3.0, Some(5.0), line("clipped\nticks")),
            (5.0, Some(11.0), line("clipped")),
            (21.0, Some(22.0), line("one")),
            (23.0, Some(24.0), line("two")),
            (24.0, Some(26.0), line("three")),
        ]
    );
    // Untimed, till the media's end; timed past its end, or not at all.
    assert_eq!(
        shown("<p begin='5s'>forever</p><p begin='2s' end='1s'>never</p><p end='0s'>no</p>"),
        [(5.0, None, line("forever"))]
    );
    assert_eq!(shown("<p>always</p>"), [(0.0, None, line("always"))]);
    // Its end or its duration's, the earlier.
    assert_eq!(
        shown("<p begin='1s' end='2s' dur='5s'>a</p><p begin='3s' end='9s' dur='1s'>b</p>"),
        [(1.0, Some(2.0), line("a")), (3.0, Some(4.0), line("b"))]
    );
    // A time it can't read is none.
    assert_eq!(
        shown("<p begin='soon' end='1s'>a</p>"),
        [(0.0, Some(1.0), line("a"))]
    );
    // Alike one after another, one cue.
    assert_eq!(
        shown(
            "<p begin='0s' end='1s'>x</p><p begin='1s' end='2s'>x</p><p begin='3s' end='4s'>x</p>"
        ),
        [(0.0, Some(2.0), line("x")), (3.0, Some(4.0), line("x"))]
    );
    // At once, in the order they're written.
    assert_eq!(
        shown("<p begin='1s' end='3s'>first</p><p begin='0s' end='2s'>second</p>"),
        [
            (0.0, Some(1.0), line("second")),
            (1.0, Some(2.0), line("first\nsecond")),
            (2.0, Some(3.0), line("first")),
        ]
    );
    // Divisions in divisions.
    assert_eq!(
        shown("<div begin='1s'><div begin='1s'><p end='1s'>a</p></div></div>"),
        [(2.0, Some(3.0), vec!["a".to_owned()])]
    );
}

/// Times that add up alike are alike, however they're written: a
/// paragraph timed by its duration, or within a division begun later,
/// that ends where the next begins doesn't overlap it, and with the same
/// words the two are one cue. Times that aren't whole nanoseconds show
/// within half of one of what they say.
#[test]
fn times_that_add_up_alike_are_alike() {
    let line = |words: &str| vec![words.to_owned()];
    // 1 ms, and 8 ms after it, is past 9 ms in floating point.
    assert_eq!(
        shown("<p begin='1ms' dur='8ms'>a</p><p begin='9ms' end='10ms'>a</p>"),
        [(0.001, Some(0.01), line("a"))]
    );
    assert_eq!(
        shown("<p begin='1ms' dur='8ms'>a</p><p begin='9ms' end='10ms'>b</p>"),
        [
            (0.001, Some(0.009), line("a")),
            (0.009, Some(0.01), line("b"))
        ]
    );
    // Its line break shows with its words, from 9 ms till 11 ms.
    assert_eq!(
        shown("<div begin='1ms'><p begin='8ms' end='10ms'>a<br/>b</p></div>"),
        [(0.009, Some(0.011), line("a\nb"))]
    );
    // NTSC's frames: a division's begin, a paragraph's and its duration,
    // and the next paragraph's begin written as their sum, which floating
    // point has apart.
    let document = read(
        "ttp:frameRate='30' ttp:frameRateMultiplier='1000 1001'",
        "<body><div begin='1f'><p begin='2f' dur='4f'>a</p></div>\
         <p begin='7f' end='8f'>b</p></body>",
    );
    let cues = words(&document);
    let texts: Vec<_> = cues.iter().map(|(_, _, texts)| texts.clone()).collect();
    assert_eq!(texts, [line("a"), line("b")]);
    assert_eq!(cues[0].1, Some(cues[1].0), "one after the other");
    let frame = 1001.0 / 30_000.0;
    for (shown, frames) in [
        (cues[0].0, 3.0),
        (cues[1].0, 7.0),
        (cues[1].1.unwrap(), 8.0),
    ] {
        assert!((shown - frames * frame).abs() <= 0.5e-9, "{shown}");
    }
}

#[test]
fn a_span_timed_of_its_own_shows_its_part_of_its_paragraph_while_it_does() {
    let line = |words: &str| vec![words.to_owned()];
    assert_eq!(
        shown("<p begin='0s' end='4s'>a <span begin='1s' end='2s'>b</span> c</p>"),
        [
            (0.0, Some(1.0), line("a c")),
            (1.0, Some(2.0), line("a b c")),
            (2.0, Some(4.0), line("a c")),
        ]
    );
    // A line it leaves empty goes, and a space it leaves at either end.
    assert_eq!(
        shown(
            "<p begin='0s' end='2s'><span end='1s'>gone </span>stays<span end='1s'> gone</span></p>"
        ),
        [
            (0.0, Some(1.0), line("gone stays gone")),
            (1.0, Some(2.0), line("stays")),
        ]
    );
    // Kept where spaces are.
    assert_eq!(
        shown("<p begin='0s' end='2s' xml:space='preserve'><span end='1s'>x</span> y </p>"),
        [
            (0.0, Some(1.0), line("x y ")),
            (1.0, Some(2.0), line(" y "))
        ]
    );
}

#[test]
fn spaces_run_together_but_where_theyre_kept() {
    let line = |words: &str| vec![(0.0, Some(1.0), vec![words.to_owned()])];
    assert_eq!(
        shown("<p begin='0s' end='1s'>\n   Line   one\t\n <br/>  two  <span> three </span>\n</p>"),
        line("Line one\ntwo three")
    );
    assert_eq!(
        shown("<p begin='0s' end='1s' xml:space='preserve'>  a\r\n\tb </p>"),
        line("  a\n b ")
    );
    // As its parent says, unless it says otherwise.
    assert_eq!(
        shown(
            "<div xml:space='preserve'><p begin='0s' end='1s'> a <span xml:space='default'> b  c </span></p></div>"
        ),
        line(" a b c")
    );
    assert_eq!(
        words(&read(
            "xml:space='preserve'",
            "<body><p begin='0s' end='1s'> a </p></body>"
        )),
        line(" a ")
    );
    // A space kept ends its paragraph, whatever's after it.
    assert_eq!(
        shown("<p xml:space='preserve' begin='0s' end='1s'>a </p><p begin='0s' end='1s'></p>"),
        line("a ")
    );
    // Spaces alone show nothing.
    assert_eq!(
        shown("<p xml:space='preserve' begin='0s' end='1s'> \n </p>"),
        []
    );
    // References and character data.
    assert_eq!(
        shown("<p begin='0s' end='1s'>&lt;i&gt; &amp; <![CDATA[<b>]]></p>"),
        line("<i> & <b>")
    );
}

#[test]
fn styles_cascade_from_a_region_and_the_body_down_to_each_span() {
    let document = read(
        "",
        "<head><styling>\
           <style xml:id='base' tts:color='white' tts:backgroundColor='black'/>\
           <style xml:id='em' style='base' tts:fontWeight='bold'/>\
         </styling><layout>\
           <region xml:id='r' style='em' tts:color='cyan' tts:backgroundColor='red' \
             tts:textAlign='right'><style tts:fontStyle='italic'/></region>\
         </layout></head>\
         <body tts:textDecoration='underline'>\
           <div tts:backgroundColor='blue' tts:color='lime'>\
             <p begin='0s' end='1s' region='r'>A<span style='em'>B</span>\
               <span tts:visibility='hidden'>C</span>\
               <span tts:display='none'>D<span tts:visibility='visible'>E</span></span>\
               <span tts:visibility='hidden'><span tts:visibility='visible'>F</span></span>\
               <span tts:backgroundColor='transparent' tts:textDecoration='lineThrough'>G</span>\
             </p>\
           </div>\
         </body>",
    );
    let text = &document.cues[0].texts[0];
    let plain = |span: &mut Span| {
        span.italic = true;
        span.bold = true;
        span.underline = true;
        span.color = Some(0x00_FF00);
    };
    assert_eq!(text.text, "ABFG");
    assert_eq!(
        text.spans,
        [
            span(1, plain),
            span(1, |span| {
                plain(span);
                span.color = Some(0xFF_FFFF);
                span.background = Some(0x0000_00FF);
            }),
            span(1, plain),
            span(1, |span| {
                plain(span);
                span.strikeout = true;
            })
        ]
    );
    assert_eq!(text.align, Align::Right);
    // A region's own styles, and those they refer to, all apply.
    let document = read(
        "",
        "<head><styling><style xml:id='heavy' tts:fontWeight='bold'/>\
           <style xml:id='slant' tts:fontStyle='italic'/></styling>\
         <layout><region xml:id='r' style='heavy' tts:color='lime'>\
           <style style='slant' tts:color='red' tts:textDecoration='underline'/>\
         </region></layout></head>\
         <body><p begin='0s' end='1s' region='r'>a</p></body>",
    );
    assert_eq!(
        document.cues[0].texts[0].spans,
        [span(1, |span| {
            (span.bold, span.italic, span.underline) = (true, true, true);
            span.color = Some(0x00_FF00);
        })]
    );
    // A paragraph's background is its spans'.
    let document = read(
        "",
        "<body><p begin='0s' end='1s' tts:backgroundColor='#00000080'>a<span>b</span>\
         <span tts:backgroundColor='transparent'>c</span></p></body>",
    );
    assert_eq!(
        document.cues[0].texts[0].spans,
        [
            span(2, |span| span.background = Some(0x0000_0080)),
            span(1, |_| {})
        ]
    );
}

#[test]
fn a_regions_paragraphs_are_one_text_placed_where_it_is() {
    let document = read(
        "tts:extent='1920px 1080px' ttp:cellResolution='40 20'",
        "<head><layout>\
           <region xml:id='top' tts:origin='0px 108px' tts:extent='1920px 216px' \
             tts:displayAlign='center'/>\
           <region xml:id='cells' tts:origin='4c 2c' tts:extent='32c 4c'/>\
           <region tts:origin='50% 50%'/>\
           <region xml:id='twice' tts:origin='0% 0%'/>\
           <region xml:id='twice' tts:origin='8c 4c' tts:extent='16c 2c'/>\
         </layout></head>\
         <body>\
           <p begin='0s' end='2s' region='top'>one</p>\
           <p begin='0s' end='2s' region='cells'>two</p>\
           <p begin='0s' end='2s' region='top'>three</p>\
           <p begin='0s' end='2s'>four</p>\
           <p begin='0s' end='2s' region='missing'>five</p>\
           <p begin='0s' end='2s' region=''>six</p>\
           <p begin='0s' end='2s' region='twice'>eight</p>\
         </body>",
    );
    let texts = &document.cues[0].texts;
    let placed: Vec<_> = texts
        .iter()
        .map(|text| (text.text.as_str(), text.placement, text.align, text.cue_box))
        .collect();
    let cue_box = |at, anchor, across| {
        Some(CueBox {
            line: Some(Line::Share { at, anchor }),
            across: Some(across),
            align: Align::Left,
            region: None,
        })
    };
    assert_eq!(
        placed,
        [
            (
                "one\nthree",
                Placement::Middle,
                Align::Left,
                cue_box(
                    108.0_f32 / 1080.0 + 216.0 / 1080.0 * 0.5,
                    Anchor::Center,
                    (0.0, 1.0)
                )
            ),
            (
                "two",
                Placement::Top,
                Align::Left,
                cue_box(0.1, Anchor::Start, (0.1, 0.8))
            ),
            ("four\nfive\nsix", Placement::Bottom, Align::Center, None),
            // The last of an id's.
            (
                "eight",
                Placement::Top,
                Align::Left,
                cue_box(0.2, Anchor::Start, (0.2, 0.4))
            ),
        ]
    );
    // Where it can't be placed: pixels on a root of no size.
    let document = read(
        "",
        "<head><layout><region xml:id='px' tts:origin='10px 10px'/>\
         <region xml:id='whole'/></layout></head>\
         <body><p begin='0s' end='1s' region='px'>a</p><p begin='0s' end='1s'>b</p></body>",
    );
    // With what's in none.
    let [text] = &document.cues[0].texts[..] else {
        panic!("one text");
    };
    assert_eq!(
        (text.text.as_str(), text.placement, text.align, text.cue_box),
        ("a\nb", Placement::Bottom, Align::Center, None)
    );
    // A grid of whole cells, else of 32 by 15.
    let document = read(
        "ttp:cellResolution='0.5 20'",
        "<head><layout><region xml:id='c' tts:origin='8c 3c'/></layout></head>\
         <body><p begin='0s' end='1s' region='c'>a</p></body>",
    );
    assert_eq!(
        document.cues[0].texts[0].cue_box,
        cue_box(0.2, Anchor::Start, (0.25, 1.0))
    );
    // The whole root container's, its text at the top.
    let document = read(
        "",
        "<head><layout><region xml:id='whole'/></layout></head>\
         <body><p begin='0s' end='1s' region='whole'>a</p></body>",
    );
    let text = &document.cues[0].texts[0];
    assert_eq!(
        (text.placement, text.cue_box),
        (Placement::Top, cue_box(0.0, Anchor::Start, (0.0, 1.0)))
    );
}

#[test]
fn whats_neither_text_nor_its_spans_is_passed_over() {
    assert_eq!(
        shown(
            "<p begin='0s' end='1s'>a<metadata>meta</metadata><x:y xmlns:x='urn:x'>other</x:y>\
             <set tts:color='red'/>b<span><p>c</p></span></p>\
             <x:p xmlns:x='urn:x' begin='0s' end='1s'>other</x:p>\
             <span>out</span>words<div><span>out</span></div>"
        ),
        [(0.0, Some(1.0), vec!["ab".to_owned()])]
    );
    // A document's head after its body styles nothing.
    let document = read(
        "",
        "<body><p begin='0s' end='1s' style='s'>a</p></body>\
         <head><styling><style xml:id='s' tts:fontWeight='bold'/></styling></head>",
    );
    assert_eq!(document.cues[0].texts[0].spans, [span(1, |_| {})]);
}

#[test]
fn a_document_is_read_in_utf_16_by_its_mark_or_first_tag_else_utf_8_else_latin_1() {
    let document = "<tt xml:lang='ja'><body><p begin='0s' end='1s'>日本 café</p></body></tt>";
    let le: Vec<u8> = document.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let be: Vec<u8> = document.encode_utf16().flat_map(u16::to_be_bytes).collect();
    let expected = Document::read(document.as_bytes()).expect("UTF-8");
    assert_eq!(words(&expected)[0].2, ["日本 café"]);
    for (name, bytes) in [
        ("UTF-16LE", [&[0xFF, 0xFE][..], &le].concat()),
        ("UTF-16BE", [&[0xFE, 0xFF][..], &be].concat()),
        ("UTF-16LE unmarked", le),
        ("UTF-16BE unmarked", be),
        (
            "UTF-8 marked",
            [&[0xEF, 0xBB, 0xBF][..], document.as_bytes()].concat(),
        ),
    ] {
        assert_eq!(Document::read(&bytes).as_ref(), Some(&expected), "{name}");
    }
    let latin1: Vec<u8> = "<tt><body><p begin='0s' end='1s'>caf"
        .bytes()
        .chain([0xE9])
        .chain("</p></body></tt>".bytes())
        .collect();
    assert_eq!(
        words(&Document::read(&latin1).expect("Latin-1"))[0].2,
        ["café"]
    );
}

#[test]
fn whats_kept_is_what_shows() {
    let built = |body: &str| {
        let document = format!("<tt xmlns='http://www.w3.org/ns/ttml'><body>{body}</body></tt>");
        let (_, builder) = build(document.as_bytes()).expect("TTML");
        (builder.paragraphs.len(), builder.runs.len())
    };
    // Paragraphs of nothing, or timed to show never.
    assert_eq!(built("<p begin='0s' end='1s'> </p>"), (0, 0));
    assert_eq!(built("<p begin='2s' end='1s'>a<br/>b</p>"), (0, 1));
    assert_eq!(built("<p begin='2s' end='1s'>ab</p>"), (0, 0));
    // Text that's nothing once its spaces run together, or once one
    // ending it goes.
    assert_eq!(
        built("<p begin='0s' end='1s'> <span tts:color='red'> </span>a</p>"),
        (1, 1)
    );
    assert_eq!(
        built("<p begin='0s' end='1s'>a<span tts:color='red'> </span></p>"),
        (1, 1)
    );
}

/// The bytes the texts `cues` show hold, their spans' too.
pub(super) fn kept(cues: &[Shown]) -> usize {
    cues.iter()
        .flat_map(|cue| &cue.texts)
        .map(|text| text.text.len() + text.spans.len() * size_of::<Span>())
        .sum()
}

#[test]
fn what_shows_is_kept_to_a_multiple_of_what_is_read() {
    // Each moment holds all that shows then: of a paragraph of words each
    // shown from a time of its own, their count squared, kept whole.
    let spans: String = (0..3000)
        .map(|at| format!("<span begin='{at}s'>w{at} </span>"))
        .collect();
    let paragraph = format!("<p begin='0s' end='3000s'>{spans}</p>");
    // And of a long paragraph showing throughout, with others, each a
    // moment of its own, its length that many times.
    let long = "x".repeat(20_000);
    let others: String = (0..1000)
        .map(|at| format!("<p begin='{at}s' end='{}s'>y{at}</p>", at + 1))
        .collect();
    let throughout = format!("<p begin='0s' end='1000s'>{long}</p>{others}");
    for body in [paragraph, throughout] {
        let document = format!("<tt xmlns='http://www.w3.org/ns/ttml'><body>{body}</body></tt>");
        let (_, builder) = build(document.as_bytes()).expect("TTML");
        let read = builder.text.len() + builder.runs.len() * size_of::<Span>();
        let shown = Document::read(document.as_bytes()).expect("TTML");
        let kept = kept(&shown.cues);
        assert!(kept <= KEPT * read + KEPT_AT_LEAST, "{kept} of {read}");
        // As far as it's kept, it shows as it would.
        assert!(shown.cues.len() > 10, "{}", shown.cues.len());
        assert_eq!(shown.cues[0].start, 0.0);
    }
    let words = words(&read(
        "",
        "<body><p begin='0s' end='9s'><span begin='0s'>a </span><span begin='1s'>b</span></p></body>",
    ));
    assert_eq!(
        words,
        [
            (0.0, Some(1.0), vec!["a".to_owned()]),
            (1.0, Some(9.0), vec!["a b".to_owned()])
        ]
    );
}

#[test]
fn a_regions_paragraphs_are_styled_one_after_another_each_moment_its_own() {
    let spans = |body: &str| {
        let document = read("", &format!("<body>{body}</body>"));
        document
            .cues
            .iter()
            .map(|cue| (cue.texts[0].text.clone(), cue.texts[0].spans.clone()))
            .collect::<Vec<_>>()
    };
    let red = |span: &mut Span| span.color = Some(0xFF_0000);
    // Alike, one span, the line between them in it.
    assert_eq!(
        spans(
            "<p begin='0s' end='1s'>a</p><p begin='0s' end='1s'>b</p>\
             <p begin='0s' end='1s' tts:color='red'>c</p>"
        ),
        [("a\nb\nc".to_owned(), vec![span(4, |_| {}), span(1, red)])]
    );
    // A space a span between leaves, and one it leaves at the end.
    assert_eq!(
        spans(
            "<p begin='0s' end='2s'>a</p>\
             <p begin='0s' end='2s'><span end='1s'>x</span> <span tts:color='red' end='1s'>y</span></p>\
             <p begin='0s' end='2s'>b<span tts:color='red'> </span><span end='1s'>c</span></p>"
        ),
        [
            (
                "a\nx y\nb c".to_owned(),
                // The line after a paragraph its last span's.
                vec![
                    span(4, |_| {}),
                    span(2, red),
                    span(1, |_| {}),
                    span(1, red),
                    span(1, |_| {})
                ]
            ),
            ("a\nb".to_owned(), vec![span(3, |_| {})])
        ]
    );
    // Each moment's text where its own region is.
    let document = read(
        "",
        "<head><layout><region xml:id='low' tts:displayAlign='after' tts:textAlign='right'/>\
         <region xml:id='high'/></layout></head>\
         <body><p begin='0s' end='1s' region='low'>a</p><p begin='1s' end='2s' region='high'>b</p></body>",
    );
    let placed: Vec<_> = document
        .cues
        .iter()
        .map(|cue| {
            let text = &cue.texts[0];
            (
                text.placement,
                text.align,
                text.cue_box.and_then(|cue_box| cue_box.line),
            )
        })
        .collect();
    assert_eq!(
        placed,
        [
            (
                Placement::Bottom,
                Align::Right,
                Some(Line::Share {
                    at: 1.0,
                    anchor: Anchor::End
                })
            ),
            (
                Placement::Top,
                Align::Left,
                Some(Line::Share {
                    at: 0.0,
                    anchor: Anchor::Start
                })
            ),
        ]
    );
}

#[test]
fn a_text_is_as_big_as_its_first_letter_in_cells_and_its_spans_in_their_fonts() {
    let document = read(
        "ttp:cellResolution='32 10' tts:extent='640px 480px'",
        "<head><styling>\
           <style xml:id='big' tts:fontSize='2c' tts:fontFamily='Gill Sans, serif'/>\
           <style xml:id='mono' tts:fontFamily='Menlo'/>\
         </styling><layout>\
           <region xml:id='r' tts:fontSize='150%'/>\
         </layout></head>\
         <body>\
           <p begin='0s' end='1s' style='big'>Big <span style='mono'>mono</span> \
             <span tts:fontFamily='monospace'>plain</span></p>\
           <p begin='1s' end='2s'> <span tts:fontSize='96px'>tall</span> small</p>\
           <p begin='2s' end='3s' region='r'>half <span tts:fontSize='50%'>more</span></p>\
           <p begin='3s' end='4s'>plain</p>\
           <p begin='4s' end='5s' region='r'>first</p>\
           <p begin='4s' end='5s' region='r' tts:fontSize='3c'>second</p>\
           <p begin='5s' end='6s' xml:space='preserve'>  <span tts:fontSize='96px'>kept</span></p>\
           <p begin='6s' end='7s' tts:fontSize='1e30%'><span tts:fontSize='1e30%'>huge</span></p>\
           <p begin='7s' end='8s' tts:fontSize='1e-30%'><span tts:fontSize='1e-30%'>tiny</span></p>\
         </body>",
    );
    let texts: Vec<_> = document
        .cues
        .iter()
        .map(|cue| {
            let text = &cue.texts[0];
            let fonts: Vec<_> = text
                .spans
                .iter()
                .map(|span| (span.len, span.font))
                .collect();
            (text.size, text.fonts.clone(), fonts)
        })
        .collect();
    let named = vec![Arc::from("Gill Sans"), Arc::from("Menlo")];
    assert_eq!(
        texts,
        [
            (2.0, named, vec![(4, 1), (4, 2), (1, 1), (5, 0)]),
            // 96 of 480 pixels is a fifth, two of ten rows.
            (2.0, Vec::new(), vec![(10, 0)]),
            // Its region's, a share of the cell it is by default.
            (1.5, Vec::new(), vec![(9, 0)]),
            (1.0, Vec::new(), vec![(5, 0)]),
            // A region's text as big as its first paragraph's letter.
            (1.5, Vec::new(), vec![(12, 0)]),
            (2.0, Vec::new(), vec![(6, 0)]),
            // Too big or too small to be a size: the cell's.
            (1.0, Vec::new(), vec![(4, 0)]),
            (1.0, Vec::new(), vec![(4, 0)]),
        ]
    );
}
