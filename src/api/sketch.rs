//! A reader for the sketches in the descriptions of return values.
//!
//! The description of what a command returns ([`Spec::returns`](super::Spec))
//! can start with a sketch of the JSON value. `plays completions lua` makes
//! types for Lua from the sketches. The tests compare the sketches with what
//! the commands return.

/// The shape of a JSON value, as a sketch describes it.
///
/// - `{a, b: {c}}` is an object with the fields `a` and `b`.
/// - `{as window.ls, a}` is an object with the fields of an item of
///   `window.ls`, and `a`.
/// - `[{a}]` is a list.
/// - `[…]` has the same shape as the field before it, which is a list.
/// - `as block.ls` is an item of the list that `block.ls` returns.
/// - `or null` after a shape means that the value can be null.
/// - `b?` is a field that can be absent.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// A value that the sketch does not describe further.
    Value,
    Null,
    Object {
        /// The command whose items it has the fields of, and more.
        like: Option<String>,
        fields: Vec<(String, Shape)>,
    },
    List(Box<Shape>),
    /// An item of the list that this command returns.
    As(String),
    /// The same shape as the field before.
    Same,
    Or(Vec<Shape>),
    /// A field of an object that can be absent.
    Optional(Box<Shape>),
}

/// Reads the sketch at the start of `returns`.
///
/// Returns `None` if the text does not start with a valid sketch of an object
/// or a list.
pub fn sketch(returns: &str) -> Option<Shape> {
    if !returns.starts_with(['{', '[']) {
        return None;
    }
    value(&mut Tokens(returns))
}

/// The words and marks of a sketch, in turn.
struct Tokens<'a>(&'a str);

impl<'a> Tokens<'a> {
    fn peek(&self) -> Option<&'a str> {
        let rest = self.0.trim_start();
        let first = rest.chars().next()?;
        let len = if "{}[],:…?".contains(first) {
            first.len_utf8()
        } else {
            rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.'))
                .unwrap_or(rest.len())
        };
        (len > 0).then(|| &rest[..len])
    }

    fn next(&mut self) -> Option<&'a str> {
        let token = self.peek()?;
        let rest = self.0.trim_start();
        self.0 = &rest[token.len()..];
        Some(token)
    }
}

/// Whether `token` is a name.
fn is_name(token: &str) -> bool {
    token.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
}

/// A value, or several, `or` between them.
fn value(tokens: &mut Tokens) -> Option<Shape> {
    let mut alternatives = vec![alternative(tokens)?];
    while tokens.peek() == Some("or") {
        tokens.next();
        alternatives.push(alternative(tokens)?);
    }
    Some(if alternatives.len() == 1 {
        alternatives.remove(0)
    } else {
        Shape::Or(alternatives)
    })
}

/// One value.
fn alternative(tokens: &mut Tokens) -> Option<Shape> {
    match tokens.next()? {
        "{" => object(tokens),
        "[" if tokens.peek() == Some("…") => {
            tokens.next();
            (tokens.next()? == "]").then_some(Shape::Same)
        }
        "[" => {
            let item = value(tokens)?;
            (tokens.next()? == "]").then(|| Shape::List(Box::new(item)))
        }
        "as" => Some(Shape::As(
            tokens.next().filter(|id| is_name(id))?.to_owned(),
        )),
        "null" => Some(Shape::Null),
        name if is_name(name) => Some(Shape::Value),
        _ => None,
    }
}

/// An object's fields, its `{` read.
fn object(tokens: &mut Tokens) -> Option<Shape> {
    let (mut like, mut fields) = (None, Vec::new());
    loop {
        match tokens.next()? {
            "as" => like = Some(tokens.next().filter(|id| is_name(id))?.to_owned()),
            name if is_name(name) => {
                let optional = tokens.peek() == Some("?");
                if optional {
                    tokens.next();
                }
                let mut shape = if tokens.peek() == Some(":") {
                    tokens.next();
                    value(tokens)?
                } else {
                    Shape::Value
                };
                if optional {
                    shape = Shape::Optional(Box::new(shape));
                }
                fields.push((name.to_owned(), shape));
            }
            _ => return None,
        }
        match tokens.next()? {
            "," => {}
            "}" => return Some(Shape::Object { like, fields }),
            _ => return None,
        }
    }
}

#[cfg(test)]
#[path = "tests/sketch_hooks.rs"]
pub(crate) mod hooks;

#[cfg(test)]
#[path = "tests/sketch.rs"]
mod tests;
