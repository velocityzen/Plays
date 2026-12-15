use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// `name` with each letter in either case.
#[hegel::composite]
fn any_case(tc: &TestCase, name: &'static str) -> String {
    name.chars()
        .map(|c| {
            if tc.draw(gs::booleans()) {
                c.to_ascii_uppercase()
            } else {
                c.to_ascii_lowercase()
            }
        })
        .collect()
}

#[hegel::test]
fn a_styles_classes_of_a_language_read_back_as_written(tc: TestCase) {
    let value = || gs::from_regex(r"[A-Za-z][A-Za-z0-9\- ]{0,10}[A-Za-z0-9]").fullmatch(true);
    let class = hegel::tuples!(
        gs::from_regex(r"[A-Za-z][A-Za-z0-9]{0,6}").fullmatch(true),
        gs::optional(value()),
        gs::optional(value())
    );
    let written = tc.draw(gs::vecs(class).max_size(4));
    let space = || gs::from_regex(r" {0,2}").fullmatch(true);
    let mut rules = String::new();
    for (name, language, title) in &written {
        // Its keys in any case and any order, spaced or not, among
        // others: turned and maybe reversed, three keys go in each of
        // their orders.
        let mut keys = vec![format!("color{}: red", tc.draw(space()))];
        if let Some(title) = title {
            keys.push(format!(
                "{}:{}{title}",
                tc.draw(any_case("name")),
                tc.draw(space())
            ));
        }
        if let Some(language) = language {
            keys.push(format!(
                "{}{}:{language}",
                tc.draw(any_case("lang")),
                tc.draw(space())
            ));
        }
        let turned = tc.draw(gs::integers::<usize>().max_value(keys.len() - 1));
        keys.rotate_left(turned);
        if tc.draw(gs::booleans()) {
            keys.reverse();
        }
        rules.push_str(&format!("\n.{name} {{ {}; }}", keys.join("; ")));
    }
    let header = format!(
        "<SAMI><HEAD><STYLE TYPE=\"text/css\"><!--\nP {{ margin: 0 }}{rules}\n--></STYLE></HEAD><BODY>.Late {{ lang: x }}"
    );
    let read = classes(&header);
    let expected: Vec<Class> = written
        .into_iter()
        .filter_map(|(name, language, title)| {
            Some(Class {
                name,
                language: Some(language?),
                title,
            })
        })
        .collect();
    assert_eq!(read, expected, "{header}");
}

#[hegel::test]
fn any_header_is_classes_each_of_a_language(tc: TestCase) {
    let header = tc.draw(gs::text().max_size(60));
    let marked = format!("<style>{header}");
    for class in classes(&header).into_iter().chain(classes(&marked)) {
        assert!(class.language.is_some_and(|language| !language.is_empty()));
    }
}
