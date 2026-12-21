use std::collections::BTreeMap;

use hegel::TestCase;
use hegel::generators as gs;

use super::*;

fn key(tc: &TestCase) -> [u8; 32] {
    tc.draw(gs::binary().min_size(32).max_size(32))
        .try_into()
        .unwrap()
}

fn pairing(tc: &TestCase) -> Paired {
    Paired {
        id: tc.draw(gs::text().max_size(40)),
        secret: key(tc),
        accessory: tc.draw(gs::text().max_size(20)),
        accessory_key: key(tc),
    }
}

/// Any pairings kept, under any names, and kept again under an id kept
/// before, are read back whole from the file, each by its receiver's id,
/// the last kept under each id, and listed by name.
#[hegel::test]
fn pairings_kept_are_read_back_whole_from_the_file(tc: TestCase) {
    let folder = Folder::for_test("plays-pairings-any");
    let pairings = PlaysPairings::load(&folder, None);
    let mut kept = BTreeMap::new();
    for _ in 0..tc.draw(gs::integers::<usize>().min_value(1).max_value(4)) {
        // Often one kept before.
        let id = tc.draw(hegel::one_of!(
            gs::from_regex(r"[0-9a-f]{1,2}").fullmatch(true),
            gs::text().max_size(20),
        ));
        let name = tc.draw(gs::text().max_size(20));
        let paired = pairing(&tc);
        pairings.keep(&id, &name, &paired);
        kept.insert(id, (name, paired));
    }
    let again = PlaysPairings::load(&folder, None);
    for (id, (_, paired)) in &kept {
        assert_eq!(again.paired(id).as_ref(), Some(paired), "{id}");
    }
    let mut listed = again.receivers();
    listed.sort();
    let named: Vec<(String, String)> = kept.into_iter().map(|(id, (name, _))| (id, name)).collect();
    assert_eq!(listed, named);
}

/// Any pairing is read back from its text.
#[hegel::test]
fn a_pairing_is_read_back_from_its_text(tc: TestCase) {
    let paired = pairing(&tc);
    assert_eq!(from_text(&to_text(&paired)), Some(paired));
}

/// A field as the file might hold it: often text, else of another type.
fn field(tc: &TestCase, text: String) -> Option<serde_json::Value> {
    match tc.draw(gs::integers::<u8>().max_value(9)) {
        0 => None,
        1 => Some(serde_json::Value::Null),
        2 => Some(serde_json::json!(7)),
        _ => Some(serde_json::Value::String(text)),
    }
}

/// A pairing as the file keeps it, often near one that reads: an object
/// with its four fields, any of them missing or not text, or any text.
fn text(tc: &TestCase) -> String {
    let hex = |tc: &TestCase| {
        tc.draw(hegel::one_of!(
            gs::from_regex(r"[0-9a-f]{64}").fullmatch(true),
            gs::from_regex(r"[0-9a-fA-F]{60,68}").fullmatch(true),
            gs::text().max_size(10),
        ))
    };
    if tc.draw(gs::weighted_booleans(0.2)) {
        return tc.draw(gs::text().max_size(60));
    }
    let mut object = serde_json::Map::new();
    let fields = [
        ("id", tc.draw(gs::text().max_size(10))),
        ("secret", hex(tc)),
        ("receiver", tc.draw(gs::text().max_size(10))),
        ("receiver_key", hex(tc)),
    ];
    for (name, text) in fields {
        if let Some(value) = field(tc, text) {
            object.insert(name.to_owned(), value);
        }
    }
    serde_json::Value::Object(object).to_string()
}

/// 32 bytes from 64 hex digits of either case; none from anything else.
fn bytes32(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut bytes = [0; 32];
    for (byte, two) in bytes.iter_mut().zip(text.as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(two).unwrap(), 16).unwrap();
    }
    Some(bytes)
}

/// A pairing's text is read just where it has its four fields as text and
/// its keys are 32 bytes of hex, and as the text says.
#[hegel::test]
fn a_pairings_text_is_read_only_with_its_fields_and_keys_of_32_bytes(tc: TestCase) {
    let text = text(&tc);
    let said: Option<serde_json::Value> = serde_json::from_str(&text).ok();
    let field = |name: &str| said.as_ref()?.get(name)?.as_str();
    let expected = (|| {
        Some(Paired {
            id: field("id")?.to_owned(),
            secret: bytes32(field("secret")?)?,
            accessory: field("receiver")?.to_owned(),
            accessory_key: bytes32(field("receiver_key")?)?,
        })
    })();
    assert_eq!(from_text(&text), expected);
}
