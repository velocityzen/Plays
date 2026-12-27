//! The arguments of commands.
//!
//! An [`Arg`] describes one argument. Before a command runs, [`check`]
//! compares the given arguments with these descriptions. The command then
//! reads them into its own type.

use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use super::Error;

/// The description of one argument of a command.
pub struct Arg {
    pub name: &'static str,
    pub kind: Kind,
    pub required: bool,
    pub description: &'static str,
    /// Whether the value is a path or a list of paths.
    ///
    /// The user can write a path from the current folder or from `~`. The
    /// command line sends it as a full path, because Plays can run in a
    /// different folder.
    pub path: bool,
}

/// The type of an argument, with the values that it accepts.
pub enum Kind {
    /// A whole number of at least `min`.
    Integer { min: i64 },
    /// A number of at least `min`, and at most `max` if there is one.
    Number { min: f64, max: Option<f64> },
    /// Any text.
    Text,
    /// A list of at least one text.
    Texts,
    /// A list of at least one whole number, each of at least `min`.
    Integers { min: i64 },
    /// `true` or `false`.
    Toggle,
    /// One of the words that the function returns.
    Choice(fn() -> Vec<&'static str>),
    /// A list of words that the function returns. The list can be empty.
    Choices(fn() -> Vec<&'static str>),
    /// Any JSON value, including null. The command checks it itself.
    Any,
}

impl Arg {
    /// Creates an argument that the caller must give.
    pub const fn required(name: &'static str, kind: Kind, description: &'static str) -> Self {
        Self {
            name,
            kind,
            required: true,
            description,
            path: false,
        }
    }

    /// Creates an argument that the caller can leave out.
    pub const fn optional(name: &'static str, kind: Kind, description: &'static str) -> Self {
        Self {
            name,
            kind,
            required: false,
            description,
            path: false,
        }
    }

    /// Marks the argument as a path or a list of paths.
    pub const fn path(mut self) -> Self {
        self.path = true;
        self
    }

    /// Returns the description as JSON, for the request `describe` of the
    /// socket.
    pub fn describe(&self) -> Value {
        let mut described = json!({
            "name": self.name,
            "required": self.required,
            "description": self.description,
        });
        let fields = described.as_object_mut().expect("an object");
        match &self.kind {
            Kind::Integer { min } => {
                fields.insert("type".into(), "integer".into());
                fields.insert("min".into(), (*min).into());
            }
            Kind::Number { min, max } => {
                fields.insert("type".into(), "number".into());
                fields.insert("min".into(), (*min).into());
                if let Some(max) = max {
                    fields.insert("max".into(), (*max).into());
                }
            }
            Kind::Text => {
                fields.insert("type".into(), "text".into());
            }
            Kind::Texts => {
                fields.insert("type".into(), "texts".into());
            }
            Kind::Integers { min } => {
                fields.insert("type".into(), "integers".into());
                fields.insert("min".into(), (*min).into());
            }
            Kind::Toggle => {
                fields.insert("type".into(), "toggle".into());
            }
            Kind::Choice(choices) => {
                fields.insert("type".into(), "choice".into());
                fields.insert("choices".into(), choices().into());
            }
            Kind::Choices(choices) => {
                fields.insert("type".into(), "choices".into());
                fields.insert("choices".into(), choices().into());
            }
            Kind::Any => {
                fields.insert("type".into(), "any".into());
            }
        }
        described
    }

    /// Checks that the argument accepts `value`. An argument that is not
    /// required also accepts null.
    ///
    /// If it does not accept the value, the error says which values it
    /// accepts.
    pub fn check(&self, value: &Value) -> Result<(), String> {
        let name = self.name;
        match (&self.kind, value) {
            (_, Value::Null) if !self.required => Ok(()),
            (Kind::Integer { min }, Value::Number(number)) => match number.as_i64() {
                Some(n) if n >= *min => Ok(()),
                Some(_) => Err(format!("{name} is at least {min}")),
                None => Err(format!("{name} is a whole number")),
            },
            (Kind::Integer { .. }, _) => Err(format!("{name} is a whole number")),
            (Kind::Number { min, max }, Value::Number(number)) => {
                let n = number.as_f64().unwrap_or(f64::NAN);
                match max {
                    _ if n < *min => Err(format!("{name} is at least {min}")),
                    Some(max) if n > *max => Err(format!("{name} is at most {max}")),
                    _ => Ok(()),
                }
            }
            (Kind::Number { .. }, _) => Err(format!("{name} is a number")),
            (Kind::Text, Value::String(_)) => Ok(()),
            (Kind::Text, _) => Err(format!("{name} is text")),
            (Kind::Texts, Value::Array(items))
                if !items.is_empty() && items.iter().all(Value::is_string) =>
            {
                Ok(())
            }
            (Kind::Texts, _) => Err(format!("{name} is a list of text, at least one")),
            (Kind::Integers { min }, Value::Array(items)) if !items.is_empty() => {
                match items.iter().map(Value::as_i64).collect::<Option<Vec<_>>>() {
                    Some(numbers) if numbers.iter().all(|n| n >= min) => Ok(()),
                    Some(_) => Err(format!("{name} has each at least {min}")),
                    None => Err(format!("{name} is a list of whole numbers")),
                }
            }
            (Kind::Integers { .. }, _) => {
                Err(format!("{name} is a list of whole numbers, at least one"))
            }
            (Kind::Toggle, Value::Bool(_)) => Ok(()),
            (Kind::Toggle, _) => Err(format!("{name} is true or false")),
            (Kind::Any, _) => Ok(()),
            (Kind::Choice(choices), value) => {
                let choices = choices();
                match value.as_str() {
                    Some(word) if choices.contains(&word) => Ok(()),
                    _ => Err(format!("{name} is one of {}", choices.join(", "))),
                }
            }
            (Kind::Choices(choices), value) => {
                let choices = choices();
                let listed = match value {
                    Value::Array(items) => items
                        .iter()
                        .all(|item| item.as_str().is_some_and(|word| choices.contains(&word))),
                    // Lua's empty table.
                    Value::Object(fields) => fields.is_empty(),
                    _ => false,
                };
                if listed {
                    Ok(())
                } else {
                    Err(format!(
                        "{name} is a list of any of {}, none too",
                        choices.join(", ")
                    ))
                }
            }
        }
    }
}

/// Checks the arguments `args` of `command` against `takes`, the arguments
/// that it accepts.
///
/// `args` must be a JSON object, or null for no arguments. Returns
/// [`Error::BadArgs`] for an unknown argument, a missing one, or a value that
/// its argument does not accept.
pub fn check(command: &str, takes: &[Arg], args: &Value) -> Result<(), Error> {
    let empty = Map::new();
    let given = match args {
        Value::Null => &empty,
        Value::Object(given) => given,
        _ => {
            return Err(Error::bad_args(
                command,
                "its arguments are an object of them",
            ));
        }
    };
    for name in given.keys() {
        if !takes.iter().any(|arg| arg.name == name) {
            let names: Vec<&str> = takes.iter().map(|arg| arg.name).collect();
            let message = match names[..] {
                [] => format!("takes no {name}: it takes no arguments"),
                _ => format!("takes no {name}: it takes {}", names.join(", ")),
            };
            return Err(Error::bad_args(command, message));
        }
    }
    for arg in takes {
        match given.get(arg.name) {
            None if arg.required => {
                return Err(Error::bad_args(command, format!("needs {}", arg.name)));
            }
            None => {}
            Some(value) => arg
                .check(value)
                .map_err(|message| Error::bad_args(command, message))?,
        }
    }
    Ok(())
}

/// Reads the list of words of a [`Kind::Choices`] argument.
///
/// Use it in the type of a command with `#[serde(deserialize_with =
/// "args::words")]`. It reads an empty object as an empty list, because an
/// empty table from Lua arrives as an object.
pub fn words<'de, D: serde::Deserializer<'de>>(given: D) -> Result<Vec<String>, D::Error> {
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Words {
        Listed(Vec<String>),
        Empty {},
    }
    Ok(match serde::Deserialize::deserialize(given)? {
        Words::Listed(words) => words,
        Words::Empty {} => Vec::new(),
    })
}

/// Reads the arguments of `command` as the type `T`. Call [`check`] first.
///
/// Returns [`Error::BadArgs`] if the arguments do not fit the type.
pub fn read<T: DeserializeOwned>(command: &str, args: &Value) -> Result<T, Error> {
    let args = match args {
        Value::Null => Value::Object(Map::new()),
        args => args.clone(),
    };
    serde_json::from_value(args).map_err(|err| Error::bad_args(command, err.to_string()))
}

#[cfg(test)]
#[path = "tests/args.rs"]
mod tests;
