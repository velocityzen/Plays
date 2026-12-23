use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::settings::fields;
use crate::testing::{json, key, keys_in};

/// Fields a settings file might hold: Plays' own, and others, of any value.
#[hegel::composite]
fn fields(tc: &TestCase) -> Map<String, Value> {
    let known = keys_in(&serde_json::to_value(Settings::default()).unwrap());
    let fields = tc.draw(gs::vecs(hegel::tuples!(key(known.clone()), json(known))).max_size(7));
    fields.into_iter().collect()
}

#[hegel::test]
#[hegel::explicit_test_case(
    fields = serde_json::json!({ "hdr_gamma": 1.3719949776039003e293 }).as_object().unwrap().clone(),
)]
fn any_fields_read_leniently_to_settings_that_read_back_whole(tc: TestCase) {
    let fields = tc.draw(fields());
    let given: Vec<String> = fields.keys().cloned().collect();
    let (settings, unread) = leniently::<Settings>(fields);
    for at in &unread {
        let top = at.split('.').next().unwrap();
        assert!(given.iter().any(|key| key == top), "{at}");
    }
    let Value::Object(written) = serde_json::to_value(&settings).unwrap() else {
        panic!("settings are written as an object");
    };
    let (again, unread) = leniently::<Settings>(written);
    assert!(unread.is_empty(), "{unread:?}");
    assert_eq!(again, settings);
}

/// `text` imported: settings that, exported, import again as they are, or
/// why it can't be, said.
fn imports_or_says_why(text: &str) -> Option<Settings> {
    match Settings::import(text) {
        Ok(settings) => {
            let again = Settings::import(&settings.to_json().unwrap()).expect("its export imports");
            assert_eq!(again, settings, "exported and imported again");
            Some(settings)
        }
        Err(err) => {
            assert!(!err.to_string().trim().is_empty(), "nothing said");
            None
        }
    }
}

#[hegel::test]
fn any_text_imports_or_says_why(tc: TestCase) {
    imports_or_says_why(&tc.draw(gs::text()));
}

/// Plays' settings, as exported, with each number and yes-or-no among
/// them drawn anew, and each setting of a few choices set to any of them.
#[hegel::composite]
fn changed(tc: &TestCase) -> Value {
    fn change(tc: &TestCase, value: &mut Value) {
        match value {
            Value::Bool(yes) => *yes = tc.draw(gs::booleans()),
            Value::Number(number) if number.is_f64() => {
                let drawn = tc.draw(gs::floats::<f64>().allow_nan(false).allow_infinity(false));
                *number = serde_json::Number::from_f64(drawn).unwrap();
            }
            Value::Number(number) => *number = tc.draw(gs::integers::<i64>()).into(),
            Value::Array(values) => values.iter_mut().for_each(|value| change(tc, value)),
            Value::Object(fields) => fields.values_mut().for_each(|value| change(tc, value)),
            Value::Null | Value::String(_) => {}
        }
    }
    let mut settings = serde_json::to_value(Settings::default()).unwrap();
    change(tc, &mut settings);
    for field in fields::all(&[]) {
        if let fields::Kind::Choice(choices) = field.kind {
            let values: Vec<Value> = choices().into_iter().map(|(value, _)| value).collect();
            let at = format!("/{}", field.key.replace('.', "/"));
            *settings.pointer_mut(&at).expect("each setting is exported") =
                tc.draw(gs::sampled_from(values));
        }
    }
    settings
}

/// Each of them, as it's set, exports and imports again as it was.
#[hegel::test]
fn settings_changed_import_and_export_as_they_are(tc: TestCase) {
    let imported = imports_or_says_why(&tc.draw(changed()).to_string());
    assert!(
        imported.is_some(),
        "Plays' settings are a Plays settings file"
    );
}

/// Fields of a JSON object import if any is one of Plays' settings: else
/// it's some other file.
#[hegel::test]
fn any_json_imports_or_says_why(tc: TestCase) {
    let fields = tc.draw(fields());
    let defaults = serde_json::to_value(Settings::default()).unwrap();
    let plays = fields.keys().any(|key| defaults.get(key).is_some());
    let imported = imports_or_says_why(&Value::Object(fields).to_string());
    assert_eq!(imported.is_some(), plays);
}
