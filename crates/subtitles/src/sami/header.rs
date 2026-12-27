//! The header of a SAMI file, with its classes.

use super::find;

/// A class of paragraphs in a SAMI file, usually one for each language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Class {
    /// Name of the class, as the paragraphs give it, for example `KRCC`.
    pub name: String,
    /// Language of the class, for example `ko-KR`.
    pub language: Option<String>,
    /// Name of the class for the user, for example `Korean`.
    ///
    /// `None` if the header does not give one.
    pub title: Option<String>,
}

/// Returns the classes in the header of a SAMI file, in order.
///
/// A class is a style rule such as `.KRCC { Name: Korean; lang: ko-KR; }`.
/// Rules without a language are left out.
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
