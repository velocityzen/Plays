use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// `text` with references for its markup and, where `numbered`, each
/// other character by number, in decimal or hex.
fn escaped(text: &str, numbered: &[bool]) -> String {
    text.chars()
        .zip(numbered.iter().cycle())
        .map(|(c, &numbered)| match c {
            '<' => "&lt;".to_owned(),
            '>' => "&gt;".to_owned(),
            '&' => "&amp;".to_owned(),
            '"' => "&quot;".to_owned(),
            '\'' => "&apos;".to_owned(),
            c if numbered && u32::from(c) % 2 == 0 => format!("&#{};", u32::from(c)),
            c if numbered => format!("&#x{:X};", u32::from(c)),
            c => c.to_string(),
        })
        .collect()
}

#[hegel::test]
fn references_read_back_as_the_characters_they_stand_for(tc: TestCase) {
    let text = tc.draw(gs::text().max_size(30));
    let numbered = tc.draw(gs::vecs(gs::booleans()).min_size(1).max_size(8));
    assert_eq!(unescape(&escaped(&text, &numbered)), text);
}

/// The character a reference's name stands for by number, as XML writes
/// one: `#` and decimal digits, or `#x` and hex digits.
fn numbered(name: &str) -> Option<char> {
    let number = name.strip_prefix('#')?;
    let (digits, radix) = match number.strip_prefix(['x', 'X']) {
        Some(hex) => (hex, 16),
        None => (number, 10),
    };
    let digits_alone = !digits.is_empty() && digits.chars().all(|c| c.is_digit(radix));
    char::from_u32(
        u32::from_str_radix(digits, radix)
            .ok()
            .filter(|_| digits_alone)?,
    )
}

#[hegel::test]
fn other_references_are_left_as_written(tc: TestCase) {
    let name =
        tc.draw(gs::from_regex(r"[a-zA-Z]{0,5}|#[xX]?[+-]?[0-9a-fA-F]{0,7}").fullmatch(true));
    let written = format!("a&{name};b");
    let character = match name.as_str() {
        "lt" => Some('<'),
        "gt" => Some('>'),
        "amp" => Some('&'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        name => numbered(name),
    };
    let expected = character.map_or(written.clone(), |c| format!("a{c}b"));
    assert_eq!(unescape(&written), expected);
}

/// The URIs a prefix may be declared to, and the namespace each names.
const URIS: [(&str, Namespace); 5] = [
    ("http://www.w3.org/ns/ttml", Namespace::Ttml),
    ("http://www.w3.org/ns/ttml#styling", Namespace::Styling),
    ("http://www.w3.org/ns/ttml#parameter", Namespace::Parameter),
    ("http://www.w3.org/2006/10/ttaf1#style", Namespace::Styling),
    ("urn:other", Namespace::Other),
];

#[hegel::test]
fn elements_and_text_read_back_as_written(tc: TestCase) {
    let name = || gs::from_regex(r"[a-z][a-zA-Z0-9]{0,6}").fullmatch(true);
    // Each child of a prefix or none, which it may declare itself, its
    // attribute in either quote, its text any or none.
    let children = tc.draw(
        gs::vecs(hegel::tuples!(
            gs::sampled_from(vec!["", "tts", "ttp", "x"]),
            gs::optional(gs::integers::<usize>().max_value(URIS.len() - 1)),
            name(),
            gs::text().max_size(10),
            gs::booleans(),
            gs::sampled_from(vec!['\'', '"'])
        ))
        .max_size(5),
    );
    let mut document = String::from("<tt xmlns='http://www.w3.org/ns/ttml'>");
    let mut expected = vec!["<Ttml:tt >".to_owned()];
    for (prefix, declared, name, text, empty, quote) in &children {
        let qualified = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}:{name}")
        };
        let declaration = declared.map_or(String::new(), |at| {
            let colon = if prefix.is_empty() { "" } else { ":" };
            format!(" xmlns{colon}{prefix}='{}'", URIS[at].0)
        });
        let namespace = match declared {
            Some(at) => URIS[*at].1,
            None => Namespace::unbound(prefix),
        };
        let value = escaped(text, &[false]);
        if *empty {
            document.push_str(&format!(
                "<{qualified}{declaration} a={quote}{value}{quote}/>"
            ));
            expected.extend([
                format!("<{namespace:?}:{name}/ {text}>"),
                format!("</{namespace:?}:{name}>"),
            ]);
        } else {
            document.push_str(&format!("<{qualified}{declaration}>{value}</{qualified}>"));
            expected.push(format!("<{namespace:?}:{name} >"));
            if !text.is_empty() {
                expected.push(text.clone());
            }
            expected.push(format!("</{namespace:?}:{name}>"));
        }
    }
    document.push_str("</tt>");
    expected.push("</Ttml:tt>".to_owned());
    let mut reader = Reader::new(&document);
    let mut read = Vec::new();
    while let Some(token) = reader.next() {
        read.push(match token {
            Token::Start {
                name,
                attributes,
                empty,
            } => format!(
                "<{:?}:{}{} {}>",
                name.namespace,
                name.local,
                if empty { "/" } else { "" },
                attributes.get(Namespace::None, "a").unwrap_or_default()
            ),
            Token::End(name) => format!("</{:?}:{}>", name.namespace, name.local),
            Token::Text(text) => text.into_owned(),
        });
        assert!(read.len() <= document.len());
    }
    assert_eq!(read, expected, "{document}");
}

#[hegel::test]
fn any_document_is_read_to_its_end(tc: TestCase) {
    let document = tc.draw(
        gs::from_regex(r#"(<[/!?]?[a-z:]{0,4}( [a-z:]{1,4}=('[^']{0,3}'|"[^"]{0,3}"|[a-z]{0,2}))*/?>?|<!\[CDATA\[[a-z]{0,3}(\]\]>)?|<!--[a-z]{0,3}(-->)?|&[a-z#0-9]{0,4};?|[a-z ]{0,4})*"#)
            .fullmatch(true),
    );
    let mut reader = Reader::new(&document);
    let mut tokens = 0;
    while let Some(token) = reader.next() {
        tokens += 1;
        assert!(tokens <= document.len() + 1, "{document}");
        if let Token::Start { attributes, .. } = token {
            let _ = attributes.iter().count();
        }
    }
    let any = tc.draw(gs::text().max_size(40));
    let mut reader = Reader::new(&any);
    let mut tokens = 0;
    while reader.next().is_some() {
        tokens += 1;
        assert!(tokens <= any.len() + 1);
    }
}
