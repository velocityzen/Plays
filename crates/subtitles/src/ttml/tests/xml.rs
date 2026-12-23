use super::*;

/// Each token of `document`, written short: `<name a=b>`, `</name>`,
/// and text as it is.
fn tokens(document: &str) -> Vec<String> {
    let mut reader = Reader::new(document);
    let mut tokens = Vec::new();
    while let Some(token) = reader.next() {
        tokens.push(match token {
            Token::Start {
                name,
                attributes,
                empty,
            } => {
                let attributes: String = attributes
                    .iter()
                    .map(|(name, value)| format!(" {:?}:{}={value}", name.namespace, name.local))
                    .collect();
                let empty = if empty { "/" } else { "" };
                format!("<{:?}:{}{attributes}{empty}>", name.namespace, name.local)
            }
            Token::End(name) => format!("</{:?}:{}>", name.namespace, name.local),
            Token::Text(text) => text.into_owned(),
        });
    }
    tokens
}

#[test]
fn tags_and_text_are_read_in_order_an_empty_one_ended_at_once() {
    assert_eq!(
        tokens("<p a='1' b = \"x > y\">Hi<br/>there</p>"),
        [
            "<Ttml:p None:a=1 None:b=x > y>",
            "Hi",
            "<Ttml:br/>",
            "</Ttml:br>",
            "there",
            "</Ttml:p>"
        ]
    );
    // What passes by.
    assert_eq!(
        tokens(
            "\u{FEFF}<?xml version=\"1.0\"?><!DOCTYPE tt [<!ENTITY a \"b\">]>\
             <!-- a > b --><tt><?pi x?>a<![CDATA[<b>&amp;]]>b</tt>"
        ),
        ["<Ttml:tt>", "a", "<b>&amp;", "b", "</Ttml:tt>"]
    );
    // Cut short.
    assert_eq!(tokens("<p>a<span"), ["<Ttml:p>", "a", "<Ttml:span>"]);
    assert_eq!(tokens("<p>a<!-- b"), ["<Ttml:p>", "a"]);
    assert_eq!(tokens("<p>é<"), ["<Ttml:p>", "é", "<Ttml:>"]);
}

#[test]
fn references_are_read_but_ones_unknown() {
    assert_eq!(unescape("plain"), "plain");
    assert!(matches!(unescape("plain"), Cow::Borrowed(_)));
    assert_eq!(
        unescape("&lt;&gt;&amp;&quot;&apos;&#65;&#x42;&#X43;"),
        "<>&\"'ABC"
    );
    for kept in ["&nbsp;", "& b", "&#xZZ;", "&#1114112;", "a&"] {
        assert_eq!(unescape(kept), kept);
    }
    assert_eq!(
        tokens("<p a='&lt;'>&amp;</p>")[..2],
        ["<Ttml:p None:a=<>", "&"]
    );
}

#[test]
fn a_number_with_a_sign_is_no_reference() {
    for kept in ["&#+65;", "&#x+41;", "&#-1;", "&#+0;", "&# 65;"] {
        assert_eq!(unescape(kept), kept);
    }
    assert_eq!(unescape("&#65;&#x41;"), "AA");
    // One no `;` ends, before one that's read.
    assert_eq!(unescape("a & b &amp; &#6&#54;5;"), "a & b & &#665;");
}

#[test]
fn names_are_in_the_namespace_their_prefix_is_bound_to_where_they_are() {
    let document = "<tt:tt xmlns:tt='http://www.w3.org/ns/ttml' \
         xmlns:s='http://www.w3.org/ns/ttml#styling' \
         xmlns:p='http://www.w3.org/ns/ttml#parameter' p:frameRate='25' s:color='red' \
         xml:lang='en' other='x'>\
         <tt:p xmlns:s='urn:other' s:color='blue'/><tt:p s:color='green'/>\
         <x:y xmlns:x='http://www.w3.org/2006/10/ttaf1#style' x:a='1'/></tt:tt>";
    assert_eq!(
        tokens(document),
        [
            "<Ttml:tt Parameter:frameRate=25 Styling:color=red Xml:lang=en None:other=x>",
            "<Ttml:p Other:color=blue/>",
            "</Ttml:p>",
            "<Ttml:p Styling:color=green/>",
            "</Ttml:p>",
            "<Styling:y Styling:a=1/>",
            "</Styling:y>",
            "</Ttml:tt>"
        ]
    );
    // DFXP's, and a default namespace.
    assert_eq!(
        tokens(
            "<tt xmlns='http://www.w3.org/2006/04/ttaf1' xmlns:tts='http://www.w3.org/2006/04/ttaf1#styling' tts:color='red'/>"
        )[0],
        "<Ttml:tt Styling:color=red/>"
    );
    assert_eq!(
        tokens("<tt xmlns='urn:x' xmlns:a='http://www.w3.org/ns/ttml#parameter#x' a:b='1'/>")[0],
        "<Other:tt Other:b=1/>"
    );
    // TTML's fragments, but of another's namespace.
    assert_eq!(
        tokens("<tt a:b='1' c:d='2' xmlns:a='urn:x#parameter' xmlns:c='urn:x#styling'/>")[0],
        "<Ttml:tt Other:b=1 Other:d=2/>"
    );
    // Prefixes no declaration binds, as files written without them have
    // them.
    assert_eq!(
        tokens("<tt tts:color='red' ttp:tickRate='10' xml:id='a' ns:b='1'/>")[0],
        "<Ttml:tt Styling:color=red Parameter:tickRate=10 Xml:id=a Other:b=1/>"
    );
    assert_eq!(tokens("<ns:tt/>")[0], "<Other:tt/>");
    // What an element binds goes with it.
    assert_eq!(
        tokens("<p xmlns:tts='urn:x'></p><p tts:color='red'/>")[2],
        "<Ttml:p Styling:color=red/>"
    );
    // `get` finds one by namespace and name.
    let mut reader = Reader::new(document);
    let Some(Token::Start { attributes, .. }) = reader.next() else {
        panic!("a start");
    };
    assert_eq!(
        attributes.get(Namespace::Styling, "color").as_deref(),
        Some("red")
    );
    assert_eq!(attributes.get(Namespace::None, "color"), None);
    assert_eq!(
        attributes.get(Namespace::None, "other").as_deref(),
        Some("x")
    );
}

#[test]
fn a_tags_attributes_are_read_as_far_as_theyre_whole() {
    assert_eq!(tokens("<p a='1' b c='2'/>")[0], "<Ttml:p None:a=1/>");
    assert_eq!(tokens("<p a='1' b='2/>")[0], "<Ttml:p None:a=1>");
    assert_eq!(tokens("<p a=1 b='2'/>")[0], "<Ttml:p/>");
    assert_eq!(tokens("<p a=x b='x'/>")[0], "<Ttml:p/>");
    assert_eq!(tokens("<p ='1' a='2'/>")[0], "<Ttml:p/>");
    // An end tag's name, spaces around it.
    assert_eq!(tokens("<p></p >")[1], "</Ttml:p>");
}

/// `&`s that no `;` ends each look no further than the next.
#[test]
fn a_text_of_ampersands_alone_is_looked_through_once() {
    for text in ["&".repeat(10_000), "&a ".repeat(10_000)] {
        LOOKED.with(|looked| looked.set(0));
        assert_eq!(unescape(&text), text);
        let looked = LOOKED.with(std::cell::Cell::get);
        assert!(looked <= 2 * text.len(), "{looked} of {}", text.len());
    }
}
