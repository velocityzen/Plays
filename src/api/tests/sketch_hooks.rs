//! A test's check of what each command hands back, as its reference
//! sketches it.

use serde_json::Value;

use super::{Shape, sketch};
use crate::api::{Spec, find};

/// What `spec` hands back, as its reference sketches it, if it does.
pub fn of(spec: &Spec) -> Option<Shape> {
    spec.returns.and_then(sketch)
}

/// The shape of an item of what the command `id` hands back, or of all of
/// it if it isn't a list.
fn item_of(id: &str) -> Result<Shape, String> {
    let shape = find(id)
        .and_then(of)
        .ok_or_else(|| format!("{id} sketches nothing"))?;
    Ok(match shape {
        Shape::List(item) => *item,
        shape => shape,
    })
}

/// Check that what `spec` hands back, `value`, is as its reference
/// sketches it. Each test that runs a command checks it so.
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
const FAKE: &str = crate::cast::Protocol::Fake.name();
