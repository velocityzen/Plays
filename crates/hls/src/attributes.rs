//! A tag's attribute list (RFC 8216, 4.2): `NAME=value` pairs parted by
//! commas, a quoted value with commas of its own.

use std::fmt;

/// A tag's attributes, in order, each value as written: a quoted one with
/// its quotes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Attributes(Vec<(String, String)>);

impl Attributes {
    /// The attributes in `list`, all of a tag after its colon.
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

    /// The value of `name`, its quotes taken off.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.written(name).map(unquoted)
    }

    /// The value of `name`, as written.
    pub fn written(&self, name: &str) -> Option<&str> {
        (self.0.iter())
            .find(|(written, _)| written == name)
            .map(|(_, value)| value.as_str())
    }

    /// Each attribute's name and its value as written, in order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
    }

    /// `name` set to the quoted string `value`: where it was, or last.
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
