//! The values of scripts: JSON to and from the descriptors of Apple events.
//!
//! A command takes its arguments and gives its result as JSON. AppleScript
//! has records, lists, text and numbers of its own, which travel in an
//! `NSAppleEventDescriptor`.
//!
//! The keys of a record are a difficulty. AppleScript sends a key that it
//! does not know, such as `new_window`, as text. It sends a word that has a
//! meaning in AppleScript or in the dictionary of Plays, such as `time` or
//! `label`, as a code of four letters ([`WORDS`]).

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{NSAppleEventDescriptor, NSNumber, NSScriptObjectSpecifier, NSString};
use serde_json::{Map, Value};

/// Four letters that name a word or a type in an Apple event.
pub(super) type Code = u32;

/// Returns the code with these four letters.
pub(super) const fn code(letters: &[u8; 4]) -> Code {
    Code::from_be_bytes(*letters)
}

/// The words that AppleScript sends as codes, with a word for each code.
///
/// A script reads them from a result by the word alone, as in
/// `duration of theBlock`. Those of the dictionary of Plays have the same code
/// there, which a test makes sure of.
pub(super) const WORDS: &[(&str, Code)] = &[
    // The dictionary of Plays (`resources/macos/Plays.sdef`).
    ("block", code(b"Blok")),
    ("duration", code(b"pDur")),
    ("file", code(b"file")),
    ("id", code(b"ID  ")),
    ("index", code(b"pidx")),
    ("label", code(b"pLbl")),
    ("muted", code(b"pMut")),
    ("name", code(b"pnam")),
    ("playing", code(b"pPly")),
    ("url", code(b"pURL")),
    ("version", code(b"vers")),
    ("window", code(b"cwin")),
    // AppleScript.
    ("bounds", code(b"pbnd")),
    ("floating", code(b"isfl")),
    ("kind", code(b"kind")),
    ("path", code(b"FTPc")),
    ("picture", code(b"PICT")),
    ("time", code(b"time")),
    ("visible", code(b"pvis")),
];

/// The words that AppleScript sends as codes too, but cannot read back by the
/// word: `number of theBlock` counts, and `key` is the key ↩.
///
/// Results have them as text, which a script reads as `|number|`.
const UNREADABLE: &[(&str, Code)] = &[
    ("blocks", code(b"Blok")),
    ("files", code(b"file")),
    ("key", code(b"kMsg")),
    ("number", code(b"nmbr")),
    ("numbers", code(b"nmbr")),
    ("text", code(b"ctxt")),
    // Outside of `tell application "Plays"`.
    ("url", code(b"url ")),
    ("windows", code(b"cwin")),
];

/// The keys of a record that are text, with their values, in one list.
const TEXT_KEYS: Code = code(b"usrf");
/// The value `missing value`, whose type is `type`.
const MISSING: Code = code(b"msng");

/// Returns `value` as AppleScript has it. Null becomes `missing value`.
pub(super) fn to_script(value: &Value) -> Retained<NSAppleEventDescriptor> {
    match value {
        Value::Null => NSAppleEventDescriptor::descriptorWithTypeCode(MISSING),
        Value::Bool(on) => NSAppleEventDescriptor::descriptorWithBoolean(u8::from(*on)),
        Value::Number(number) => match number.as_i64().and_then(|whole| whole.try_into().ok()) {
            Some(whole) => NSAppleEventDescriptor::descriptorWithInt32(whole),
            None => {
                let number = number.as_f64().unwrap_or_default();
                NSAppleEventDescriptor::descriptorWithDouble(number)
            }
        },
        Value::String(text) => text_to_script(text),
        Value::Array(items) => {
            let list = NSAppleEventDescriptor::listDescriptor();
            for item in items {
                append(&list, &to_script(item));
            }
            list
        }
        Value::Object(fields) => record(fields),
    }
}

fn text_to_script(text: &str) -> Retained<NSAppleEventDescriptor> {
    NSAppleEventDescriptor::descriptorWithString(&NSString::from_str(text))
}

fn append(list: &NSAppleEventDescriptor, item: &NSAppleEventDescriptor) {
    // An index of 0 is after the last item.
    list.insertDescriptor_atIndex(item, 0);
}

/// `fields` as a record: each with its code, if AppleScript reads its word
/// as one, or else with its name as text.
fn record(fields: &Map<String, Value>) -> Retained<NSAppleEventDescriptor> {
    let record = NSAppleEventDescriptor::recordDescriptor();
    let named = NSAppleEventDescriptor::listDescriptor();
    for (name, value) in fields {
        let value = to_script(value);
        match WORDS.iter().find(|(word, _)| word == name) {
            Some(&(_, code)) => record.set_keyed(code, &value),
            None => {
                append(&named, &text_to_script(name));
                append(&named, &value);
            }
        }
    }
    if named.numberOfItems() > 0 {
        record.set_keyed(TEXT_KEYS, &named);
    }
    record
}

/// Returns the arguments that a script gave as JSON, for a command that takes
/// arguments with these `names`.
///
/// `named` returns the id of a window or a block that the script named, such
/// as `block 2`, if there is one. A record or a list without anything in it gives
/// null, as no arguments do.
pub(super) fn arguments(
    given: &NSAppleEventDescriptor,
    names: &[&str],
    named: &dyn Fn(&NSScriptObjectSpecifier) -> Option<String>,
) -> Result<Value, String> {
    match from_script(given, names, named)? {
        // `{}` is an empty list in AppleScript.
        Value::Array(items) if items.is_empty() => Ok(Value::Null),
        none_or_record @ (Value::Null | Value::Object(_)) => Ok(none_or_record),
        _ => Err("the arguments must be a record, such as {time:90}".to_owned()),
    }
}

/// `given` as JSON, whose keys, if it is a record, are among `names`.
fn from_script(
    given: &NSAppleEventDescriptor,
    names: &[&str],
    named: &dyn Fn(&NSScriptObjectSpecifier) -> Option<String>,
) -> Result<Value, String> {
    let kind = given.kind();
    Ok(match &kind.to_be_bytes() {
        b"null" => Value::Null,
        b"type" if given.typeCodeValue() == MISSING => Value::Null,
        b"true" | b"fals" | b"bool" => (given.booleanValue() != 0).into(),
        b"shor" | b"long" | b"comp" | b"ushr" | b"magn" | b"ucom" | b"sing" | b"doub" | b"exte"
        | b"ldbl" => number(given.doubleValue())?,
        b"utxt" | b"TEXT" | b"utf8" | b"ut16" => text(given).into(),
        b"list" => {
            let items = (1..=given.numberOfItems()).filter_map(|at| given.descriptorAtIndex(at));
            items
                .map(|item| from_script(&item, &[], named))
                .collect::<Result<Vec<Value>, String>>()?
                .into()
        }
        b"reco" => fields(given, names, named)?.into(),
        b"obj " => match NSScriptObjectSpecifier::objectSpecifierWithDescriptor(given)
            .and_then(|specifier| named(&specifier))
        {
            Some(id) => id.into(),
            None => file(given).ok_or("an argument names nothing that is open")?,
        },
        letters => file(given).ok_or_else(|| {
            let letters = String::from_utf8_lossy(letters);
            format!("no argument can be a value of the type {}", letters.trim())
        })?,
    })
}

fn text(given: &NSAppleEventDescriptor) -> String {
    given
        .stringValue()
        .map(|text| text.to_string())
        .unwrap_or_default()
}

/// The path of the file or the alias that `given` is, if it is one.
fn file(given: &NSAppleEventDescriptor) -> Option<Value> {
    let path = given.fileURLValue()?.path()?;
    Some(path.to_string().into())
}

/// `number`, as a whole number if it is one: a command that takes only whole
/// numbers takes `2.0` too.
fn number(number: f64) -> Result<Value, String> {
    /// The whole numbers up to here are exact.
    const EXACT: f64 = 9_007_199_254_740_992.0;
    if number.fract() == 0.0 && number.abs() <= EXACT {
        return Ok((number as i64).into());
    }
    serde_json::Number::from_f64(number)
        .map(Value::Number)
        .ok_or_else(|| "a number is too large".to_owned())
}

/// The fields of the record `given`.
///
/// Text keys come in the case in which the script first wrote them. Names of
/// arguments are all in lower case.
fn fields(
    given: &NSAppleEventDescriptor,
    names: &[&str],
    named: &dyn Fn(&NSScriptObjectSpecifier) -> Option<String>,
) -> Result<Map<String, Value>, String> {
    let mut fields = Map::new();
    for at in 1..=given.numberOfItems() {
        let Some(value) = given.descriptorAtIndex(at) else {
            continue;
        };
        let key = given.key_at(at);
        if key != TEXT_KEYS {
            fields.insert(
                word(key, names)?.to_owned(),
                from_script(&value, &[], named)?,
            );
            continue;
        }
        for at in (1..value.numberOfItems()).step_by(2) {
            if let Some((key, value)) = value
                .descriptorAtIndex(at)
                .zip(value.descriptorAtIndex(at + 1))
            {
                fields.insert(text(&key).to_lowercase(), from_script(&value, &[], named)?);
            }
        }
    }
    Ok(fields)
}

/// The word that AppleScript sent as `code`: one of `names`, if any is, as
/// two words can have the same code.
fn word(code: Code, names: &[&str]) -> Result<&'static str, String> {
    let words = || {
        WORDS
            .iter()
            .chain(UNREADABLE)
            .filter(|&&(_, of)| of == code)
            .map(|&(word, _)| word)
    };
    words()
        .find(|word| names.contains(word))
        .or_else(|| words().next())
        .ok_or_else(|| {
            let letters = code.to_be_bytes();
            let letters = String::from_utf8_lossy(&letters);
            format!("the key «{letters}» is no argument: write its name between bars, as |name|")
        })
}

/// The methods of a descriptor that take or return a [`Code`]. The bindings of
/// objc2 have them only together with those of all of Core Services.
pub(super) trait Coded {
    /// Returns the type of the value.
    fn kind(&self) -> Code;
    /// Returns the key of a field of a record. The first field is 1.
    fn key_at(&self, at: isize) -> Code;
    /// Sets the field of a record with this key.
    fn set_keyed(&self, key: Code, value: &NSAppleEventDescriptor);
    /// Returns an attribute of an event, such as what `tell` names.
    fn attribute(&self, key: Code) -> Option<Retained<NSAppleEventDescriptor>>;
}

impl Coded for NSAppleEventDescriptor {
    fn kind(&self) -> Code {
        // SAFETY: the method takes nothing and returns a `DescType`, which is
        // a `u32`.
        unsafe { msg_send![self, descriptorType] }
    }

    fn key_at(&self, at: isize) -> Code {
        // SAFETY: the method takes an `NSInteger` and returns an `AEKeyword`,
        // which is a `u32`. It returns 0 past the last field.
        unsafe { msg_send![self, keywordForDescriptorAtIndex: at] }
    }

    fn set_keyed(&self, key: Code, value: &NSAppleEventDescriptor) {
        // SAFETY: the method takes a descriptor and an `AEKeyword`, which is a
        // `u32`, and returns nothing.
        unsafe { msg_send![self, setDescriptor: value, forKeyword: key] }
    }

    fn attribute(&self, key: Code) -> Option<Retained<NSAppleEventDescriptor>> {
        // SAFETY: the method takes an `AEKeyword`, which is a `u32`, and
        // returns a descriptor or nil.
        unsafe { msg_send![self, attributeDescriptorForKeyword: key] }
    }
}

/// Returns `value` as an object that Cocoa gives to a script by the type that
/// the dictionary says. Null, a list or an object becomes `None`, which the
/// script gets as `missing value`.
pub(super) fn to_object(value: &Value) -> Option<Retained<AnyObject>> {
    let number = |number: Retained<NSNumber>| {
        Retained::into_super(Retained::into_super(Retained::into_super(number)))
    };
    match value {
        Value::Bool(on) => Some(number(NSNumber::numberWithBool(*on))),
        Value::Number(given) => Some(number(match given.as_i64() {
            Some(whole) => NSNumber::numberWithLongLong(whole),
            None => NSNumber::numberWithDouble(given.as_f64()?),
        })),
        Value::String(text) => Some(Retained::into_super(Retained::into_super(
            NSString::from_str(text),
        ))),
        _ => None,
    }
}

/// Returns the value that Cocoa read from a script for a property. `None` is
/// `missing value`.
pub(super) fn from_object(object: Option<&AnyObject>) -> Value {
    let Some(object) = object else {
        return Value::Null;
    };
    if let Some(text) = object.downcast_ref::<NSString>() {
        return text.to_string().into();
    }
    match object.downcast_ref::<NSNumber>() {
        Some(given) if given.class() == NSNumber::numberWithBool(true).class() => {
            given.as_bool().into()
        }
        Some(given) => number(given.as_f64()).unwrap_or_default(),
        None => Value::Null,
    }
}

#[cfg(test)]
#[path = "tests/values+macos.rs"]
mod tests;
