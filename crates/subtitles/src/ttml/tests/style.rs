use super::*;
use crate::ttml::xml::{Reader, Token};

/// What `<s {attributes}/>` says, `tts:` bound to TTML's styles.
fn style(attributes: &str) -> Style {
    with_tag(attributes, |attributes| {
        Style::read(attributes, &mut Vec::new())
    })
}

/// `read` of the attributes of `<s {attributes}/>`.
fn with_tag<T>(attributes: &str, read: impl FnOnce(&Attributes<'_, '_>) -> T) -> T {
    let document = format!("<s xmlns:tts='http://www.w3.org/ns/ttml#styling' {attributes}/>");
    let mut reader = Reader::new(&document);
    let Some(Token::Start { attributes, .. }) = reader.next() else {
        panic!("a tag");
    };
    read(&attributes)
}

#[test]
fn colours_are_hex_rgb_rgba_or_named() {
    for (value, rgba) in [
        ("#ff8000", Some(0xFF80_00FF)),
        ("#FF800080", Some(0xFF80_0080)),
        ("rgb(255,128,0)", Some(0xFF80_00FF)),
        ("rgba(255, 128, 0, 128)", Some(0xFF80_0080)),
        ("red", Some(0xFF00_00FF)),
        ("transparent", Some(0)),
        ("magenta", Some(0xFF00_FFFF)),
        ("cyan", Some(0x00FF_FFFF)),
        ("#f80", None),
        ("#+1234567", None),
        ("#ff80zz", None),
        ("rgb(256,0,0)", None),
        ("rgb(1,2)", None),
        ("rgb(1,2,3,4)", None),
        ("rgba(1,2,3)", None),
        ("rgb(1,2,3", None),
        ("nocolor", None),
    ] {
        assert_eq!(color(value), rgba, "{value}");
    }
}

#[test]
fn an_elements_styling_attributes_say_how_it_looks() {
    let read = style(
        "tts:color='#ff0000' tts:backgroundColor='#000000c0' tts:fontWeight='bold' \
         tts:fontStyle='italic' tts:textDecoration='underline lineThrough' \
         tts:textAlign='center' tts:displayAlign='after' tts:visibility='hidden' \
         tts:origin='10% 80%' tts:extent='80px 2c' tts:fontSize='2c' color='blue'",
    );
    assert_eq!(
        read,
        Style {
            color: Some(0xFF_0000),
            background: Some(Some(0x0000_00C0)),
            bold: Some(true),
            italic: Some(true),
            underline: Some(true),
            strikeout: Some(true),
            text_align: Some(Align::Center),
            hidden: Some(true),
            display_none: false,
            display_align: Some(Anchor::End),
            origin: Some([Length::Share(0.1), Length::Share(0.8)]),
            extent: Some([Length::Pixels(80.0), Length::Cells(2.0)]),
            font_size: Some(FontSize::Is(Length::Cells(2.0))),
            font: None,
        }
    );
    assert_eq!(style(""), Style::default());
    assert_eq!(style("tts:color=' red '").color, Some(0xFF_0000));
}

/// What a value says, as a change to a style that says nothing.
type Said = fn(&mut Style);

#[test]
fn each_value_a_styling_attribute_takes_says_what_it_does() {
    let table: &[(&str, Said)] = &[
        ("backgroundColor='transparent'", |s| {
            s.background = Some(None)
        }),
        ("backgroundColor='#ffffff00'", |s| s.background = Some(None)),
        ("fontWeight='normal'", |s| s.bold = Some(false)),
        ("fontStyle='oblique'", |s| s.italic = Some(true)),
        ("fontStyle='reverseOblique'", |s| s.italic = Some(true)),
        ("fontStyle='normal'", |s| s.italic = Some(false)),
        ("textDecoration='none'", |s| {
            (s.underline, s.strikeout) = (Some(false), Some(false));
        }),
        ("textDecoration='noUnderline noLineThrough overline'", |s| {
            (s.underline, s.strikeout) = (Some(false), Some(false));
        }),
        ("textAlign='left'", |s| s.text_align = Some(Align::Left)),
        ("textAlign='start'", |s| s.text_align = Some(Align::Left)),
        ("textAlign='justify'", |s| s.text_align = Some(Align::Left)),
        ("textAlign='right'", |s| s.text_align = Some(Align::Right)),
        ("textAlign='end'", |s| s.text_align = Some(Align::Right)),
        ("displayAlign='before'", |s| {
            s.display_align = Some(Anchor::Start)
        }),
        ("displayAlign='justify'", |s| {
            s.display_align = Some(Anchor::Start)
        }),
        ("displayAlign='center'", |s| {
            s.display_align = Some(Anchor::Center)
        }),
        ("visibility='visible'", |s| s.hidden = Some(false)),
        ("display='none'", |s| s.display_none = true),
        ("display='auto'", |_| {}),
        ("origin='auto'", |_| {}),
        ("extent='auto'", |_| {}),
        ("extent='contain'", |_| {}),
        ("origin='1.5c 0px'", |s| {
            s.origin = Some([Length::Cells(1.5), Length::Pixels(0.0)]);
        }),
    ];
    for (attribute, said) in table {
        let mut expected = Style::default();
        said(&mut expected);
        assert_eq!(style(&format!("tts:{attribute}")), expected, "{attribute}");
    }
}

#[test]
fn what_a_styling_attribute_cant_take_is_passed_over() {
    for passed in [
        "tts:color='nocolor'",
        "tts:fontWeight='heavy'",
        "tts:fontStyle='slanted'",
        "tts:textAlign='middle'",
        "tts:displayAlign='bottom'",
        "tts:visibility='gone'",
        "tts:origin='10%'",
        "tts:origin='10% 20% 30%'",
        "tts:origin='10em 20%'",
        "tts:origin='x% 20%'",
        "tts:origin='inf% 20%'",
    ] {
        assert_eq!(style(passed), Style::default(), "{passed}");
    }
    // And what was read stays.
    assert_eq!(
        style("tts:fontWeight='bold' tts:fontWeight='heavy'").bold,
        Some(true)
    );
    assert_eq!(
        style("tts:origin='1% 2%' tts:origin='x'").origin,
        Some([Length::Share(0.01), Length::Share(0.02)])
    );
    let kept =
        style("tts:color='red' tts:color='x' tts:backgroundColor='red' tts:backgroundColor='x'");
    assert_eq!(
        (kept.color, kept.background),
        (Some(0xFF_0000), Some(Some(0xFF00_00FF)))
    );
    // But `auto` is none.
    let auto = style("tts:origin='1% 2%' tts:extent='3% 4%' tts:origin='auto' tts:extent='auto'");
    assert_eq!((auto.origin, auto.extent), (None, None));
}

#[test]
fn a_style_over_another_says_what_it_says_and_the_rest_is_the_others() {
    let under = style(
        "tts:color='red' tts:fontWeight='bold' tts:backgroundColor='blue' \
         tts:displayAlign='after' tts:origin='1% 2%' tts:extent='3% 4%' tts:display='none'",
    );
    let over = style("tts:color='lime' tts:fontStyle='italic'");
    // Each of what it says.
    let every = style(
        "tts:color='red' tts:backgroundColor='blue' tts:fontWeight='bold' \
         tts:fontStyle='italic' tts:textDecoration='underline lineThrough' \
         tts:textAlign='right' tts:visibility='hidden' tts:display='none' \
         tts:displayAlign='center' tts:origin='1% 2%' tts:extent='3% 4%' \
         tts:fontSize='2c' tts:fontFamily='Serif'",
    );
    assert_eq!(Style::default().and(&every), every);
    assert_eq!(every.and(&Style::default()), every);
    let opposite = style(
        "tts:color='blue' tts:backgroundColor='red' tts:fontWeight='normal' \
         tts:fontStyle='normal' tts:textDecoration='none' tts:textAlign='left' \
         tts:visibility='visible' tts:displayAlign='after' tts:origin='5% 6%' \
         tts:extent='7% 8%' tts:fontSize='10px' tts:fontFamily='monospace'",
    );
    // But `display`, which none over it undoes.
    assert_eq!(
        every.and(&opposite),
        Style {
            display_none: true,
            ..opposite
        }
    );
    let both = under.and(&over);
    assert_eq!(both.color, Some(0x00_FF00));
    assert_eq!((both.bold, both.italic), (Some(true), Some(true)));
    assert_eq!(both.background, Some(Some(0x0000_FFFF)));
    assert!(both.display_none);
    assert_eq!(over.and(&Style::default()), over);
    assert_eq!(Style::default().and(&under), under);
    // What's inside takes its look, but not what's behind it nor its
    // region's place.
    let inherited = under.inherited();
    assert_eq!(
        (inherited.color, inherited.bold),
        (Some(0xFF_0000), Some(true))
    );
    assert_eq!(
        (
            inherited.background,
            inherited.display_none,
            inherited.display_align,
            inherited.origin,
            inherited.extent
        ),
        (None, false, None, None, None)
    );
}

#[test]
fn font_sizes_are_lengths_down_or_shares_of_what_theyre_in() {
    for (value, size) in [
        ("2c", Some(FontSize::Is(Length::Cells(2.0)))),
        ("24px", Some(FontSize::Is(Length::Pixels(24.0)))),
        ("10%", Some(FontSize::Times(0.1))),
        ("1c 2c", Some(FontSize::Is(Length::Cells(2.0)))),
        ("2c 150%", Some(FontSize::Times(1.5))),
        ("150%", Some(FontSize::Times(1.5))),
        ("2em", Some(FontSize::Times(2.0))),
        ("1c 2c 3c", None),
        ("0c", None),
        ("-1c", None),
        ("0%", None),
        ("NaNem", None),
        ("1e39%", None),
        ("1e39c", None),
        ("xem", None),
        ("big", None),
        ("", None),
    ] {
        assert_eq!(
            style(&format!("tts:fontSize='{value}'")).font_size,
            size,
            "{value}"
        );
    }
    // What was read stays.
    let size = |attributes: &str| style(attributes).font_size;
    assert_eq!(
        size("tts:fontSize='2c' tts:fontSize='x'"),
        size("tts:fontSize='2c'")
    );
    // Over another, a share of it; a length its own.
    let and = |under: &str, over: &str| {
        let style = |value: &str| style(&format!("tts:fontSize='{value}'"));
        style(under).and(&style(over)).font_size
    };
    assert_eq!(and("2c", "150%"), Some(FontSize::Is(Length::Cells(3.0))));
    assert_eq!(and("40px", "50%"), Some(FontSize::Is(Length::Pixels(20.0))));
    assert_eq!(and("200%", "2em"), Some(FontSize::Times(4.0)));
    assert_eq!(and("2c", "1c"), Some(FontSize::Is(Length::Cells(1.0))));
    assert_eq!(and("2c", "x"), Some(FontSize::Is(Length::Cells(2.0))));
    assert_eq!(and("x", "50%"), Some(FontSize::Times(0.5)));
    // In cells, on a root container of so many rows and pixels.
    assert_eq!(FontSize::Times(1.5).cells(None, 15.0), Some(1.5));
    assert_eq!(
        FontSize::Is(Length::Cells(2.0)).cells(None, 15.0),
        Some(2.0)
    );
    assert_eq!(
        FontSize::Is(Length::Pixels(144.0)).cells(Some(1080.0), 15.0),
        Some(2.0)
    );
    assert_eq!(FontSize::Is(Length::Pixels(144.0)).cells(None, 15.0), None);
}

#[test]
fn a_font_is_the_first_family_named_a_generic_one_the_settings() {
    let mut fonts = Vec::new();
    let mut font = |value: &str| {
        with_tag(&format!("tts:fontFamily=\"{value}\""), |attributes| {
            Style::read(attributes, &mut fonts).font
        })
    };
    assert_eq!(font("Arial, sansSerif"), Some(Some(0)));
    assert_eq!(font("'Times New Roman', serif"), Some(Some(1)));
    assert_eq!(font(" Arial "), Some(Some(0)));
    assert_eq!(font("proportionalSansSerif, Arial"), Some(None));
    assert_eq!(font("default"), Some(None));
    assert_eq!(font("''"), None);
    assert_eq!(font(""), None);
    // What was read stays.
    assert_eq!(font("Arial\" tts:fontFamily=\""), Some(Some(0)));
    assert_eq!(fonts, [Arc::from("Arial"), Arc::from("Times New Roman")]);
    // A sheet's styles and an element's own name the sheet's fonts.
    let mut sheet = Sheet::default();
    with_tag("xml:id='a' tts:fontFamily='Mono'", |attributes| {
        sheet.add(attributes)
    });
    sheet.resolve();
    let own = with_tag("style='a' tts:fontFamily='Sans'", |attributes| {
        sheet.of(attributes)
    });
    assert_eq!(
        (sheet.referred("a").font, own.font),
        (Some(Some(0)), Some(Some(1)))
    );
    assert_eq!(sheet.fonts, [Arc::from("Mono"), Arc::from("Sans")]);
}

#[test]
fn lengths_are_shares_of_the_root_container() {
    assert_eq!(Length::Share(0.25).share(None, 32.0), Some(0.25));
    assert_eq!(Length::Pixels(480.0).share(Some(1920.0), 32.0), Some(0.25));
    assert_eq!(Length::Pixels(480.0).share(None, 32.0), None);
    assert_eq!(Length::Pixels(480.0).share(Some(0.0), 32.0), None);
    assert_eq!(Length::Cells(8.0).share(None, 32.0), Some(0.25));
}

#[test]
fn styles_refer_to_others_in_order_the_latter_over_the_former() {
    let mut sheet = Sheet::default();
    for attributes in [
        "xml:id='base' tts:color='red' tts:fontWeight='bold'",
        "xml:id='italic' style='base' tts:fontStyle='italic' tts:color='lime'",
        "xml:id='blue' tts:color='blue'",
        "xml:id='loop' style='loop again' tts:textAlign='center'",
        "xml:id='again' style='loop'",
        "xml:id='later' style='last'",
        "xml:id='last' tts:color='yellow'",
        "tts:color='white'",
    ] {
        with_tag(attributes, |attributes| sheet.add(attributes));
    }
    sheet.resolve();
    let italic = sheet.referred("italic");
    assert_eq!(
        (italic.color, italic.bold, italic.italic),
        (Some(0x00_FF00), Some(true), Some(true))
    );
    assert_eq!(sheet.referred("italic blue").color, Some(0x00_00FF));
    assert_eq!(sheet.referred("blue italic").color, Some(0x00_FF00));
    assert_eq!(sheet.referred(" blue  missing ").color, Some(0x00_00FF));
    assert_eq!(sheet.referred(""), Style::default());
    // Styles that refer round and round: each its own, and one referred
    // back to while it's worked out passed over.
    assert_eq!(sheet.referred("loop").text_align, Some(Align::Center));
    assert_eq!(sheet.referred("again"), Style::default());
    assert_eq!(sheet.referred("again loop").text_align, Some(Align::Center));
    let mut pair = Sheet::default();
    for attributes in [
        "xml:id='a' style='b' tts:color='red'",
        "xml:id='b' style='a'",
    ] {
        with_tag(attributes, |attributes| pair.add(attributes));
    }
    pair.resolve();
    assert_eq!(
        (pair.referred("a").color, pair.referred("b").color),
        (Some(0xFF_0000), None)
    );
    // Set out after it.
    assert_eq!(sheet.referred("later").color, Some(0xFF_FF00));
    // Followed so far, and no further.
    let mut chain = Sheet::default();
    for at in 0..100 {
        let color = if at == 99 { "tts:color='red'" } else { "" };
        let attributes = format!("xml:id='s{at}' style='s{}' {color}", at + 1);
        with_tag(&attributes, |attributes| chain.add(attributes));
    }
    chain.resolve();
    assert_eq!(chain.referred("s0").color, None);
    assert_eq!(chain.referred("s98").color, Some(0xFF_0000));
    // An element's own attributes over the styles it refers to.
    let own = with_tag(
        "style='italic' tts:color='blue' tts:fontWeight='normal'",
        |attributes| sheet.of(attributes),
    );
    assert_eq!(
        (own.color, own.bold, own.italic),
        (Some(0x00_00FF), Some(false), Some(true))
    );
    // One without an id, which can't be referred to, isn't kept.
    let mut unnamed = Sheet::default();
    with_tag("tts:color='red'", |attributes| unnamed.add(attributes));
    assert!(unnamed.styles.is_empty());
    // The last of an id.
    with_tag("xml:id='blue' tts:color='red'", |attributes| {
        sheet.add(attributes)
    });
    sheet.resolve();
    assert_eq!(sheet.referred("blue").color, Some(0xFF_0000));
}
