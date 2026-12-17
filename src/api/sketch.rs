//! The sketches of what commands hand back, as their reference writes
//! them before saying what it is: read for the Lua types (`plays
//! completions lua`), and, in tests, to check what each command hands
//! back.

/// What a command hands back, as its reference sketches it before saying
/// what it is: `{a, b: {c}}` an object, `[{a}]` a list, `[…]` as the field
/// before, `as block.ls` an item of what that command hands back, `or
/// null` if there may be none, and `b?` a field that may not be there.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// A value, unsketched.
    Value,
    Null,
    Object {
        /// The command whose items it has the fields of, and more.
        like: Option<String>,
        fields: Vec<(String, Shape)>,
    },
    List(Box<Shape>),
    /// An item of what the command hands back.
    As(String),
    /// As the field before.
    Same,
    Or(Vec<Shape>),
    /// An object's field that may not be there.
    Optional(Box<Shape>),
}

/// What `returns` sketches, if it starts with one.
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
