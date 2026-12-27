use std::collections::BTreeSet;
use std::fs;

use hegel::TestCase;
use hegel::generators as gs;
use serde_json::{Map, Value, json};

use super::*;

/// A key's hex as a file might hold it: often one that reads.
fn key(tc: &TestCase) -> Value {
    match tc.draw(gs::integers::<u8>().max_value(5)) {
        0 | 1 => json!(tc.draw(gs::from_regex(r"[0-9a-f]{64}").fullmatch(true))),
        2 => json!(tc.draw(gs::from_regex(r"[0-9a-fA-F]{62,66}").fullmatch(true))),
        3 => json!(tc.draw(gs::text().max_size(20))),
        4 => json!(7),
        _ => Value::Null,
    }
}

/// What `receiving.json` might hold: mostly what it's saved as, with any
/// part missing, of another type, or unreadable; or any text.
fn file(tc: &TestCase) -> String {
    if tc.draw(gs::weighted_booleans(0.15)) {
        return tc.draw(gs::text().max_size(80));
    }
    let mut root = Map::new();
    if tc.draw(gs::weighted_booleans(0.8)) {
        root.insert("secret".into(), key(tc));
    }
    if tc.draw(gs::weighted_booleans(0.2)) {
        let kept = match tc.draw(gs::integers::<u8>().max_value(2)) {
            0 => json!(true),
            1 => json!(false),
            _ => json!("yes"),
        };
        root.insert("in_keychain".into(), kept);
    }
    if tc.draw(gs::weighted_booleans(0.8)) {
        let mut senders = Map::new();
        for _ in 0..tc.draw(gs::integers::<usize>().max_value(3)) {
            let id = tc.draw(gs::from_regex(r"[A-Z0-9-]{0,12}").fullmatch(true));
            let sender = match tc.draw(gs::integers::<u8>().max_value(4)) {
                0 | 1 => json!({"key": key(tc), "name": tc.draw(gs::text().max_size(12))}),
                2 => json!({"key": key(tc)}),
                3 => key(tc),
                _ => json!({}),
            };
            senders.insert(id, sender);
        }
        root.insert("senders".into(), Value::Object(senders));
    }
    if tc.draw(gs::weighted_booleans(0.1)) {
        root.insert("other".into(), json!(1));
    }
    Value::Object(root).to_string()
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

/// What a file of `text` holds, as receiving reads it: an object whose
/// `secret` is text or null, whose `in_keychain` is true or false, and
/// whose `senders` are objects with a `key` and a `name` of text, any of
/// them missing, and nothing else read. Its secret where the file keeps it
/// and it reads, and its senders, by id, with their keys.
struct Read {
    own: Option<[u8; 32]>,
    in_keychain: bool,
    senders: Vec<(String, Option<[u8; 32]>)>,
}

fn what_it_holds(text: &str) -> Option<Read> {
    let Value::Object(root) = serde_json::from_str::<Value>(text).ok()? else {
        return None;
    };
    let secret = match root.get("secret") {
        None | Some(Value::Null) => None,
        Some(Value::String(secret)) => Some(secret),
        Some(_) => return None,
    };
    let in_keychain = match root.get("in_keychain") {
        None => false,
        Some(Value::Bool(kept)) => *kept,
        Some(_) => return None,
    };
    let senders = match root.get("senders") {
        None => Map::new(),
        Some(Value::Object(senders)) => senders.clone(),
        Some(_) => return None,
    };
    let mut read = Vec::new();
    for (id, sender) in senders {
        let Value::Object(sender) = sender else {
            return None;
        };
        let key = match sender.get("key") {
            None => None,
            Some(Value::String(key)) => bytes32(key),
            Some(_) => return None,
        };
        if !matches!(sender.get("name"), None | Some(Value::String(_))) {
            return None;
        }
        read.push((id, key));
    }
    let own = secret.filter(|_| !in_keychain).and_then(|s| bytes32(s));
    Some(Read {
        own,
        in_keychain,
        senders: read,
    })
}

/// Whatever its file holds, receiving has one key from then on, kept for
/// the next time: the one the file holds where it reads, else one made
/// now, and then no sender is kept. Where it says that the keychain keeps
/// the key, and there's none, it has no key, and keeps the senders. Those it
/// lists, by key and by name, are those the file holds with keys that read.
#[hegel::test]
fn whatever_its_file_holds_it_has_one_key_and_the_senders_that_read(tc: TestCase) {
    let folder = Folder::for_test("receiving-kept-any");
    let path = folder.file(FILE).unwrap();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text = file(&tc);
    fs::write(&path, &text).unwrap();
    let read = what_it_holds(&text);

    let kept = Kept::load(&folder, None);
    let public = |kept: &Kept| kept.identity().ok().map(|identity| identity.public());
    let identity = public(&kept);
    if read.as_ref().is_some_and(|read| read.in_keychain) {
        assert_eq!(identity, None, "in no keychain");
    } else {
        assert!(identity.is_some());
    }
    if let Some(own) = read.as_ref().and_then(|read| read.own) {
        assert_eq!(identity, Some(peers::identity(own).public()), "its own");
    }
    assert_eq!(public(&kept), identity, "one key");
    assert_eq!(public(&Kept::load(&folder, None)), identity, "kept");

    let senders: Vec<(String, [u8; 32])> = match read {
        Some(read) if read.own.is_some() || read.in_keychain => read
            .senders
            .into_iter()
            .filter_map(|(id, key)| Some((id, key?)))
            .collect(),
        _ => Vec::new(),
    };
    let mut senders = senders;
    senders.sort();
    let listed: Vec<(String, [u8; 32])> = kept
        .senders()
        .into_iter()
        .map(|sender| (sender.id, sender.key))
        .collect();
    assert_eq!(listed, senders);
    let named: BTreeSet<String> = kept
        .senders_by_name()
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    let ids: BTreeSet<String> = senders.into_iter().map(|(id, _)| id).collect();
    assert_eq!(named, ids);
}
