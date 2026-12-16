//! The sketches of what commands hand back, as their reference writes
//! them before saying what it is: read for the Lua types (`plays
//! completions lua`), and, in tests, to check what each command hands
//! back.

#[cfg(test)]
use serde_json::Value;

#[cfg(test)]
use super::Spec;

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

/// What `spec` hands back, as its reference sketches it, if it does.
#[cfg(test)]
pub fn of(spec: &Spec) -> Option<Shape> {
    spec.returns.and_then(sketch)
}

/// The shape of an item of what the command `id` hands back, or of all of
/// it if it isn't a list.
#[cfg(test)]
fn item_of(id: &str) -> Result<Shape, String> {
    let shape = super::find(id)
        .and_then(of)
        .ok_or_else(|| format!("{id} sketches nothing"))?;
    Ok(match shape {
        Shape::List(item) => *item,
        shape => shape,
    })
}

/// Check that what `spec` hands back, `value`, is as its reference
/// sketches it. Each test that runs a command checks it so.
#[cfg(test)]
pub fn check(spec: &Spec, value: &Value) {
    let Some(shape) = of(spec) else {
        return;
    };
    if let Err(why) = fits(&shape, value, spec.id) {
        panic!(
            "{} hands back what the command reference doesn't say: {why}",
            spec.id
        );
    }
}

/// Whether `value`, at `at`, is as `shape` sketches it: an object with
/// the fields it names and no others, those not optional there; a list
/// of what its items are; one of what it may be.
#[cfg(test)]
pub fn fits(shape: &Shape, value: &Value, at: &str) -> Result<(), String> {
    match shape {
        Shape::Value => Ok(()),
        Shape::Null if value.is_null() => Ok(()),
        Shape::Null => Err(format!("{at} is {value}, not null")),
        Shape::Optional(shape) => fits(shape, value, at),
        Shape::Same => Err(format!("{at} is as the field before, which it has none")),
        Shape::As(id) => fits(&item_of(id)?, value, at),
        Shape::List(item) => {
            let items = value
                .as_array()
                .ok_or_else(|| format!("{at} is {value}, not a list"))?;
            items
                .iter()
                .enumerate()
                .try_for_each(|(index, value)| fits(item, value, &format!("{at}[{index}]")))
        }
        Shape::Or(alternatives) => {
            let mut why = Vec::new();
            for shape in alternatives {
                match fits(shape, value, at) {
                    Ok(()) => return Ok(()),
                    Err(err) => why.push(err),
                }
            }
            Err(why.join(", nor "))
        }
        Shape::Object { like, fields } => {
            let object = value
                .as_object()
                .ok_or_else(|| format!("{at} is {value}, not an object"))?;
            let mut all = Vec::new();
            if let Some(like) = like {
                match item_of(like)? {
                    Shape::Object { fields, .. } => all.extend(fields),
                    _ => return Err(format!("{at} is as {like}, whose items aren't objects")),
                }
            }
            all.extend(fields.iter().cloned());
            let unsketched: Vec<&String> = object
                .keys()
                .filter(|key| !all.iter().any(|(name, _)| name == *key) && *key != FAKE)
                .collect();
            let missing: Vec<&String> = all
                .iter()
                .filter(|(name, shape)| {
                    !object.contains_key(name) && !matches!(shape, Shape::Optional(_))
                })
                .map(|(name, _)| name)
                .collect();
            if !unsketched.is_empty() || !missing.is_empty() {
                return Err(format!(
                    "{at} has {unsketched:?}, which it doesn't sketch, and has no {missing:?}"
                ));
            }
            let mut before: Option<&Shape> = None;
            for (name, shape) in &all {
                let shape = match shape {
                    Shape::Optional(shape) => shape,
                    shape => shape,
                };
                let shape = match shape {
                    Shape::Same => {
                        before.ok_or_else(|| format!("{at}.{name} has no field before"))?
                    }
                    shape => shape,
                };
                before = Some(shape);
                if let Some(value) = object.get(name) {
                    fits(shape, value, &format!("{at}.{name}"))?;
                }
            }
            Ok(())
        }
    }
}

/// The protocol of the fake devices tests find, which no reference names:
/// `cast.ls` has their devices by it.
#[cfg(test)]
const FAKE: &str = crate::cast::Protocol::Fake.name();

#[cfg(test)]
#[path = "tests/sketch.rs"]
mod tests;
