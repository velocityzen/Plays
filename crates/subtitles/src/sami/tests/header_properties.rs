use hegel::TestCase;
use hegel::generators as gs;

use super::*;

#[hegel::test]
fn a_styles_classes_of_a_language_read_back_as_written(tc: TestCase) {
    let value = || gs::from_regex(r"[A-Za-z][A-Za-z0-9\- ]{0,10}[A-Za-z0-9]").fullmatch(true);
    let class = hegel::tuples!(
        gs::from_regex(r"[A-Za-z][A-Za-z0-9]{0,6}").fullmatch(true),
        gs::optional(value()),
        gs::optional(value())
    );
    let written = tc.draw(gs::vecs(class).max_size(4));
    let rules: String = written
        .iter()
        .map(|(name, language, title)| {
            let mut rule = format!("\n.{name} {{");
            if let Some(title) = title {
                rule.push_str(&format!(" Name: {title};"));
            }
            if let Some(language) = language {
                rule.push_str(&format!(" lang: {language};"));
            }
            rule.push_str(" }");
            rule
        })
        .collect();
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
