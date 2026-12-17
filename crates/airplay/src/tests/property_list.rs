use super::*;

/// An object in a binary property list made here.
#[derive(Clone, Debug)]
pub(super) enum Object {
    Integer(u8),
    /// One letter.
    Text(u8),
    /// The objects it names, by index.
    Array(Vec<usize>),
    /// Its keys' and values' objects, by index.
    Dictionary(Vec<(usize, usize)>),
}

/// `objects` as a binary property list, the first its root.
pub(super) fn binary(objects: &[Object]) -> Vec<u8> {
    let mut bytes = b"bplist00".to_vec();
    let mut offsets = Vec::new();
    let refs = |bytes: &mut Vec<u8>, refs: &mut dyn Iterator<Item = usize>| {
        for child in refs {
            bytes.extend(u16::try_from(child).unwrap().to_be_bytes());
        }
    };
    for object in objects {
        offsets.push(bytes.len());
        match object {
            Object::Integer(n) => bytes.extend([0x10, *n]),
            Object::Text(letter) => bytes.extend([0x51, *letter]),
            Object::Array(children) => {
                token(&mut bytes, 0xa0, children.len());
                refs(&mut bytes, &mut children.iter().copied());
            }
            Object::Dictionary(entries) => {
                token(&mut bytes, 0xd0, entries.len());
                refs(&mut bytes, &mut entries.iter().map(|&(key, _)| key));
                refs(&mut bytes, &mut entries.iter().map(|&(_, value)| value));
            }
        }
    }
    let table = bytes.len();
    for offset in offsets {
        bytes.extend(u32::try_from(offset).unwrap().to_be_bytes());
    }
    bytes.extend(trailer(4, 2, objects.len() as u64, table as u64));
    bytes
}

/// A collection's token, `kind` its type, and how many it holds: in the
/// token, else after it.
fn token(bytes: &mut Vec<u8>, kind: u8, len: usize) {
    let len = u16::try_from(len).unwrap();
    if len < 0x0f {
        bytes.push(kind | u8::try_from(len).unwrap());
    } else {
        bytes.extend([kind | 0x0f, 0x11]);
        bytes.extend(len.to_be_bytes());
    }
}

/// A binary list's trailer: its sizes, how many objects it has and where
/// their offsets are, the first its root.
fn trailer(offset_size: u8, ref_size: u8, objects: u64, table: u64) -> Vec<u8> {
    let mut trailer = vec![0; 6];
    trailer.extend([offset_size, ref_size]);
    trailer.extend(objects.to_be_bytes());
    trailer.extend(0u64.to_be_bytes());
    trailer.extend(table.to_be_bytes());
    trailer
}

/// `levels` arrays, each naming the next twice, the last naming a number:
/// 2^(levels + 1) - 1 values once read.
fn doubling(levels: usize) -> Vec<Object> {
    let mut objects: Vec<Object> = (1..=levels).map(|k| Object::Array(vec![k, k])).collect();
    objects.push(Object::Integer(7));
    objects
}

/// `levels` arrays, each holding the next, the last holding a number.
fn nested(levels: usize) -> Vec<Object> {
    let mut objects: Vec<Object> = (1..=levels).map(|k| Object::Array(vec![k])).collect();
    objects.push(Object::Integer(7));
    objects
}

fn xml_nested(levels: usize) -> Vec<u8> {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><plist version=\"1.0\">{}<integer>7</integer>{}</plist>",
        "<array>".repeat(levels),
        "</array>".repeat(levels),
    )
    .into_bytes()
}

/// Arrays nested `levels` deep, the innermost holding a number.
fn value_nested(levels: usize) -> Value {
    (0..levels).fold(Value::from(7), |inner, _| Value::Array(vec![inner]))
}

/// A dictionary of `entries` numbers.
fn numbers(entries: usize) -> Value {
    Value::Dictionary(
        (0..entries)
            .map(|n| (n.to_string(), Value::from(n as u64)))
            .collect(),
    )
}

#[test]
fn a_device_s_dictionary_reads_back() {
    let mut display = Dictionary::new();
    display.insert("widthPixelsMax".into(), Value::from(3840));
    display.insert("heightPixelsMax".into(), Value::from(2160));
    let mut info = Dictionary::new();
    info.insert("name".into(), Value::from("Living Room"));
    info.insert(
        "displays".into(),
        Value::Array(vec![Value::Dictionary(display)]),
    );
    let mut bytes = Vec::new();
    plist::to_writer_binary(&mut bytes, &Value::Dictionary(info.clone())).unwrap();
    assert_eq!(dictionary(&bytes), Some(info));
}

#[test]
fn arrays_each_naming_the_next_twice_are_refused_before_they_expand() {
    // 2^31 values from 98 bytes of objects.
    let bytes = binary(&doubling(30));
    assert!(!Binary::fits(&bytes));
    assert_eq!(read(&bytes), None);
}

#[test]
fn shared_arrays_that_expand_within_the_limit_are_read() {
    let bytes = binary(&doubling(12));
    assert!(Binary::fits(&bytes));
    let value = read(&bytes).expect("8,191 values are read");
    let mut values = 0;
    let mut stack = vec![&value];
    while let Some(value) = stack.pop() {
        values += 1;
        if let Value::Array(array) = value {
            stack.extend(array);
        }
    }
    assert_eq!(values, 8191);
    assert!(!Binary::fits(&binary(&doubling(13))));
}

#[test]
fn a_dictionary_s_keys_and_values_both_count() {
    // 1 + 2 × 4,999 values, and 1 + 2 × 5,000.
    assert!(fits(&numbers(4999)));
    assert!(!fits(&numbers(5000)));
    // One key naming a text, its value 12 doubling arrays: 2 + 8,191
    // values, and 2 + 16,383.
    let dictionary = |levels: usize| {
        let mut objects = vec![Object::Dictionary(vec![(1, 2)]), Object::Text(b'k')];
        objects.extend(doubling(levels).into_iter().map(|object| match object {
            Object::Array(children) => Object::Array(children.iter().map(|k| k + 2).collect()),
            other => other,
        }));
        binary(&objects)
    };
    assert!(Binary::fits(&dictionary(12)));
    assert!(read(&dictionary(12)).is_some());
    assert!(!Binary::fits(&dictionary(13)));
}

#[test]
fn values_still_waiting_to_be_counted_count_toward_the_most() {
    // A text list of a value and an array of `inner`: 3 + `inner` values,
    // the first counted last.
    let list = |inner: usize| format!("(1,({}))", vec!["1"; inner].join(",")).into_bytes();
    assert!(read(&list(MOST_VALUES - 3)).is_some());
    assert_eq!(read(&list(MOST_VALUES - 2)), None);
    // Three levels of about the most each, well within 64 KiB.
    let levels = format!("({0},({0},({0})))", vec!["1"; 9_000].join(","));
    assert!(levels.len() <= MOST_BYTES);
    assert_eq!(read(levels.as_bytes()), None);
}

#[test]
fn nesting_32_deep_is_read_and_33_refused() {
    assert!(fits(&value_nested(32)));
    assert!(!fits(&value_nested(33)));
    assert!(Binary::fits(&binary(&nested(32))));
    assert!(!Binary::fits(&binary(&nested(33))));
    assert!(read(&binary(&nested(32))).is_some());
    assert!(read(&xml_nested(32)).is_some());
    assert_eq!(read(&xml_nested(33)), None);
}

#[test]
fn an_array_named_deeper_than_where_it_was_first_measured_is_measured_there_too() {
    // The root names the second array of a 32-deep chain, 32 deep with
    // the root, then the chain's first: 33 deep.
    let mut objects = vec![Object::Array(vec![2, 1])];
    objects.extend(nested(32).into_iter().map(|object| match object {
        Object::Array(children) => Object::Array(children.iter().map(|k| k + 1).collect()),
        other => other,
    }));
    assert!(!Binary::fits(&binary(&objects)));
}

#[test]
fn a_text_list_nested_as_deep_as_64_kib_allows_is_refused_without_recursing() {
    let bytes = xml_nested(4300);
    assert!(bytes.len() <= MOST_BYTES);
    // A small stack, which dropping it by recursion would overflow.
    let read = std::thread::Builder::new()
        .stack_size(64 * 1024)
        .spawn(move || read(&bytes).is_none())
        .unwrap()
        .join()
        .unwrap();
    assert!(read);
}

#[test]
fn a_list_past_64_kib_is_refused() {
    let mut bytes = Vec::new();
    plist::to_writer_binary(&mut bytes, &Value::Data(vec![0; MOST_BYTES])).unwrap();
    assert_eq!(read(&bytes), None);
    let mut bytes = Vec::new();
    plist::to_writer_binary(&mut bytes, &Value::Data(vec![0; MOST_BYTES - 100])).unwrap();
    assert!(read(&bytes).is_some());
}

#[test]
fn an_array_that_names_itself_is_refused() {
    let objects = [Object::Array(vec![1]), Object::Array(vec![0])];
    assert!(!Binary::fits(&binary(&objects)));
}

#[test]
fn a_reference_past_the_objects_is_refused() {
    let objects = [Object::Array(vec![5]), Object::Integer(1)];
    assert!(!Binary::fits(&binary(&objects)));
}

#[test]
fn a_list_too_short_for_a_trailer_is_refused() {
    assert!(!Binary::fits(b"bplist00"));
}

#[test]
fn a_text_list_shorter_than_plist_reads_to_tell_its_format_is_read() {
    assert_eq!(read(b"()"), Some(Value::Array(Vec::new())));
    assert_eq!(read(b"{}"), Some(Value::Dictionary(Dictionary::new())));
    let one = Value::Array(vec![Value::String("a".into())]);
    assert_eq!(read(b"(a)"), Some(one));
    assert_eq!(read(b"a"), Some(Value::String("a".into())));
}

#[test]
fn a_short_list_that_isnt_one_is_refused() {
    for bytes in [&b""[..], b"(", b"(a", b")", b"{a}"] {
        assert_eq!(read(bytes), None, "{:?}", String::from_utf8_lossy(bytes));
    }
}

#[test]
fn a_list_is_logged_on_one_line_with_data_as_its_length() {
    let info: Dictionary = [
        ("model", Value::String("3900X".into())),
        ("ready", Value::Boolean(true)),
        ("width", Value::Integer(1920.into())),
        ("rate", Value::Real(0.5)),
        ("pk", Value::Data(vec![7; 32])),
        (
            "displays",
            Value::Array(vec![
                Value::Dictionary(Dictionary::new()),
                Value::Array(Vec::new()),
            ]),
        ),
        ("uid", Value::Uid(plist::Uid::new(3))),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value))
    .collect();
    assert_eq!(
        brief_dictionary(&info),
        "{model: \"3900X\", ready: true, width: 1920, rate: 0.5, pk: <32 bytes>, \
         displays: [{}, []], uid: uid 3}"
    );
}

#[test]
fn text_with_quotes_and_line_breaks_stays_on_one_line() {
    let said = Value::String("a \"b\"\nc".into());
    assert_eq!(brief(&said), "\"a \\\"b\\\"\\nc\"");
}
