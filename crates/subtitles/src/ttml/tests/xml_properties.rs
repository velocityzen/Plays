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

#[hegel::test]
fn elements_and_text_read_back_as_written(tc: TestCase) {
    let name = || gs::from_regex(r"[a-z][a-zA-Z0-9]{0,6}").fullmatch(true);
    let children = tc.draw(
        gs::vecs(hegel::tuples!(
            name(),
            gs::text().min_size(1).max_size(10),
            gs::booleans()
        ))
        .max_size(5),
    );
    let mut document = String::from("<tt xmlns='http://www.w3.org/ns/ttml'>");
    for (name, text, empty) in &children {
        if *empty {
            document.push_str(&format!("<{name} a='{}'/>", escaped(text, &[false])));
        } else {
            document.push_str(&format!("<{name}>{}</{name}>", escaped(text, &[false])));
        }
    }
    document.push_str("</tt>");
    let mut reader = Reader::new(&document);
    let mut read = Vec::new();
    while let Some(token) = reader.next() {
        read.push(match token {
            Token::Start {
                name,
                attributes,
                empty,
            } => format!(
                "<{}{} {}>",
                name.local,
                if empty { "/" } else { "" },
                attributes.get(Namespace::None, "a").unwrap_or_default()
            ),
            Token::End(name) => format!("</{}>", name.local),
            Token::Text(text) => text.into_owned(),
        });
        assert!(read.len() <= document.len());
    }
    let mut expected = vec!["<tt >".to_owned()];
    for (name, text, empty) in children {
        if empty {
            expected.extend([format!("<{name}/ {text}>"), format!("</{name}>")]);
        } else {
            expected.extend([format!("<{name} >"), text, format!("</{name}>")]);
        }
    }
    expected.push("</tt>".to_owned());
    assert_eq!(read, expected);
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
