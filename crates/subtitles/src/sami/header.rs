//! A SAMI file's header: the classes its STYLE sets out.

use super::find;

/// A class a SAMI file's STYLE sets out: its name, as paragraphs name it
/// (`<P Class=KRCC>`), its language (`lang`), and what it's called
/// (`Name`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Class {
    pub name: String,
    pub language: Option<String>,
    pub title: Option<String>,
}

/// The classes `header`'s STYLE sets out, in order: those of its rules
/// for a class (`.KRCC { Name: Korean; lang: ko-KR; }`) that give a
/// language.
pub fn classes(header: &str) -> Vec<Class> {
    let Some(style) = find(header, "<STYLE").map(|at| &header[at..]) else {
        return Vec::new();
    };
    let style = &style[..find(style, "</STYLE").unwrap_or(style.len())];
    let mut classes = Vec::new();
    let mut rest = style;
    while let Some(open) = rest.find('{') {
        let selector = rest[..open].rsplit(['>', '\n']).next().unwrap_or("");
        let Some(close) = rest[open..].find('}') else {
            break;
        };
        let rules = &rest[open + 1..open + close];
        rest = &rest[open + close + 1..];
        let Some(name) = selector.trim().strip_prefix('.') else {
            continue;
        };
        let value = |key: &str| {
            rules.split(';').find_map(|rule| {
                let (name, value) = rule.split_once(':')?;
                let value = value.trim();
                (name.trim().eq_ignore_ascii_case(key) && !value.is_empty())
                    .then(|| value.to_owned())
            })
        };
        if let Some(language) = value("lang") {
            classes.push(Class {
                name: name.trim().to_owned(),
                language: Some(language),
                title: value("name"),
            });
        }
    }
    classes
}

#[cfg(test)]
#[path = "tests/header.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/header_properties.rs"]
mod properties;
