//! The attribute list of a playlist tag, as defined in RFC 8216, section 4.2.

use std::fmt;

/// The attributes of a playlist tag, in the order that the tag lists them.
///
/// An attribute list is a series of `NAME=value` pairs with commas between
/// them. A quoted value can contain commas. Each value is stored exactly as
/// written, with its quotes. The [`Display`](fmt::Display) implementation
/// writes the list back in the same form.
///
/// # Examples
///
/// ```
/// use hls::Attributes;
///
/// let attributes = Attributes::parse(r#"TYPE=AUDIO,NAME="English, stereo""#);
///
/// assert_eq!(attributes.get("TYPE"), Some("AUDIO"));
/// assert_eq!(attributes.get("NAME"), Some("English, stereo"));
/// assert_eq!(attributes.written("NAME"), Some(r#""English, stereo""#));
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Attributes(Vec<(String, String)>);

impl Attributes {
    /// Parses an attribute list, which is the part of a tag after its colon.
    ///
    /// This function does not fail. It skips text that is not a `NAME=value`
    /// pair at the end of the list.
    pub fn parse(list: &str) -> Self {
        let mut found = Vec::new();
        let mut rest = list;
        while let Some((name, after)) = rest.split_once('=') {
            let end = match after.strip_prefix('"') {
                Some(quoted) => quoted.find('"').map_or(after.len(), |close| close + 2),
                None => after.find(',').unwrap_or(after.len()),
            };
            found.push((name.trim().to_owned(), after[..end].to_owned()));
            rest = after[end..].strip_prefix(',').unwrap_or(&after[end..]);
        }
        Self(found)
    }

    /// Returns the value of the attribute `name`, without its quotes.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.written(name).map(unquoted)
    }

    /// Returns the value of the attribute `name` exactly as written, with its
    /// quotes if it has them.
    pub fn written(&self, name: &str) -> Option<&str> {
        (self.0.iter())
            .find(|(written, _)| written == name)
            .map(|(_, value)| value.as_str())
    }

    /// Sets the attribute `name` to `value`, and puts quotes around it.
    ///
    /// An attribute that is already in the list keeps its position. A new
    /// attribute goes at the end.
    pub fn set_quoted(&mut self, name: &str, value: &str) {
        let quoted = format!("\"{value}\"");
        match self.0.iter_mut().find(|(written, _)| written == name) {
            Some((_, written)) => *written = quoted,
            None => self.0.push((name.to_owned(), quoted)),
        }
    }
}

/// As written in a tag: `NAME=value`, parted by commas.
impl fmt::Display for Attributes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (at, (name, value)) in self.0.iter().enumerate() {
            if at > 0 {
                f.write_str(",")?;
            }
            write!(f, "{name}={value}")?;
        }
        Ok(())
    }
}

/// `value` without the quotes around it, if it has them: a quote left
/// open is taken off too.
fn unquoted(value: &str) -> &str {
    match value.strip_prefix('"') {
        Some(quoted) => quoted.strip_suffix('"').unwrap_or(quoted),
        None => value,
    }
}

#[cfg(test)]
#[path = "tests/attributes.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/attributes_properties.rs"]
mod properties;
