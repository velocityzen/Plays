use std::collections::HashSet;

use hegel::TestCase;
use objc2_foundation::{NSArray, NSObject};
use serde_json::json;

use super::*;
use crate::scripting::tests::{DICTIONARY, attribute};
use crate::testing;

/// `given` as the arguments of a command that takes `names`, where a script
/// names no window or block.
fn read(given: &NSAppleEventDescriptor, names: &[&str]) -> Result<Value, String> {
    arguments(given, names, &|_| None)
}

/// A record with one field, whose key is the code `key`.
fn keyed(key: &[u8; 4], value: &Value) -> Retained<NSAppleEventDescriptor> {
    let record = NSAppleEventDescriptor::recordDescriptor();
    record.set_keyed(code(key), &to_script(value));
    record
}

/// Returns `value` as a script hands it back: with the names of fields in
/// lower case, and numbers as whole ones where they are.
fn as_read(value: Value) -> Value {
    match value {
        Value::Number(given) => number(given.as_f64().unwrap()).unwrap(),
        Value::Array(items) => items.into_iter().map(as_read).collect(),
        Value::Object(fields) => fields
            .into_iter()
            .map(|(key, value)| (key.to_lowercase(), as_read(value)))
            .collect::<Map<_, _>>()
            .into(),
        value => value,
    }
}

/// Whether two fields of an object in `value` differ only in case.
fn same_but_for_case(value: &Value) -> bool {
    match value {
        Value::Array(items) => items.iter().any(same_but_for_case),
        Value::Object(fields) => {
            let names: HashSet<String> = fields.keys().map(|key| key.to_lowercase()).collect();
            names.len() < fields.len() || fields.values().any(same_but_for_case)
        }
        _ => false,
    }
}

/// What a script gets from one command, it can hand to the next.
#[hegel::test]
fn a_result_reads_back_as_arguments(tc: TestCase) {
    let words = WORDS.iter().chain(UNREADABLE);
    let words: Vec<String> = words.map(|&(word, _)| word.to_owned()).collect();
    let given = tc.draw(testing::json(words));
    tc.assume(given.is_object() && !same_but_for_case(&given));
    assert_eq!(read(&to_script(&given), &[]), Ok(as_read(given)));
}

#[test]
fn arguments_are_a_record_or_nothing() {
    for nothing in [json!(null), json!([])] {
        assert_eq!(
            read(&to_script(&nothing), &[]),
            Ok(Value::Null),
            "{nothing}"
        );
    }
    assert_eq!(
        read(
            &to_script(&json!({"time": 90, "new_window": true})),
            &["time"]
        ),
        Ok(json!({"time": 90, "new_window": true}))
    );
    for other in [json!([1]), json!("time"), json!(90), json!(false)] {
        assert_eq!(
            read(&to_script(&other), &[]).unwrap_err(),
            "the arguments must be a record, such as {time:90}",
            "{other}"
        );
    }
}

#[test]
fn a_key_that_two_words_share_is_the_one_that_the_command_takes() {
    let number = keyed(b"nmbr", &json!(2));
    assert_eq!(read(&number, &["number"]), Ok(json!({"number": 2})));
    assert_eq!(read(&number, &["numbers"]), Ok(json!({"numbers": 2})));
    let file = keyed(b"file", &json!("/a"));
    assert_eq!(read(&file, &["files"]), Ok(json!({"files": "/a"})));
    assert_eq!(read(&file, &["path"]), Ok(json!({"file": "/a"})));
    assert_eq!(
        read(&keyed(b"zzzz", &json!(1)), &[]).unwrap_err(),
        "the key «zzzz» is no argument: write its name between bars, as |name|"
    );
}

#[test]
fn a_file_is_its_path_and_a_value_of_no_kind_that_commands_take_is_refused() {
    let record = NSAppleEventDescriptor::recordDescriptor();
    let url = objc2_foundation::NSURL::fileURLWithPath(&NSString::from_str("/tmp/A film.mp4"));
    record.set_keyed(
        code(b"FTPc"),
        &NSAppleEventDescriptor::descriptorWithFileURL(&url),
    );
    assert_eq!(read(&record, &[]), Ok(json!({"path": "/tmp/A film.mp4"})));

    let record = NSAppleEventDescriptor::recordDescriptor();
    record.set_keyed(
        code(b"time"),
        &NSAppleEventDescriptor::descriptorWithEnumCode(code(b"yes ")),
    );
    assert_eq!(
        read(&record, &["time"]).unwrap_err(),
        "no argument can be a value of the type enum"
    );
}

#[test]
fn a_whole_number_stays_whole_and_one_past_any_is_refused() {
    assert_eq!(number(2.0), Ok(json!(2)));
    assert_eq!(number(-0.5), Ok(json!(-0.5)));
    assert!(number(1e300).unwrap().is_f64());
    assert_eq!(number(f64::INFINITY).unwrap_err(), "a number is too large");
    assert_eq!(number(f64::NAN).unwrap_err(), "a number is too large");
}

/// Two words with one code would hide each other in a result, and so would a
/// code that the dictionary has for another word.
#[test]
fn each_word_has_a_code_of_its_own_the_one_in_the_dictionary() {
    for (at, (word, code)) in WORDS.iter().enumerate() {
        let others = &WORDS[at + 1..];
        assert!(
            others.iter().all(|(other, of)| other != word && of != code),
            "{word}"
        );
        assert!(
            UNREADABLE.iter().all(|(other, _)| other != word) || *word == "url",
            "{word} is readable or it is not"
        );
    }
    let mut found = 0;
    for tag in DICTIONARY.split('<') {
        let Some((name, letters)) = attribute(tag, "name").zip(attribute(tag, "code")) else {
            continue;
        };
        if !tag.starts_with("property") && !tag.starts_with("class") {
            continue;
        }
        let name = name.to_lowercase();
        for &(word, code) in WORDS {
            let same_code = code.to_be_bytes() == *letters.as_bytes();
            assert_eq!(word == name, same_code, "{name} as {word}");
            found += usize::from(same_code);
        }
    }
    assert!(found >= 12, "{found}");
}

#[test]
fn a_property_is_an_object_of_its_type_and_reads_back() {
    for value in [
        json!(true),
        json!(false),
        json!(80),
        json!(1.5),
        json!("Film"),
    ] {
        let object = to_object(&value).unwrap();
        assert_eq!(from_object(Some(&object)), value);
    }
    for none in [json!(null), json!([1]), json!({"a": 1})] {
        assert!(to_object(&none).is_none(), "{none}");
    }
    assert_eq!(from_object(None), Value::Null);
    let list = NSArray::<NSObject>::new();
    assert_eq!(from_object(Some(&list)), Value::Null, "no list sets one");
}
