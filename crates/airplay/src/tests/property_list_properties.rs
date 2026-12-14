use std::collections::{HashMap, HashSet};

use hegel::TestCase;
use hegel::generators::{self as gs, Generator, PrintableGenerator};

use super::tests::{Object, binary};
use super::*;

/// How many values object `index` expands to and how deep it nests, as
/// plist reads it: each array and dictionary again wherever it's named.
/// One named inside itself, on `path`, expands without end.
fn expanded(
    objects: &[Object],
    index: usize,
    known: &mut HashMap<usize, (u128, usize)>,
    path: &mut HashSet<usize>,
) -> (u128, usize) {
    if let Some(&size) = known.get(&index) {
        return size;
    }
    if path.contains(&index) {
        return (u128::MAX, usize::MAX);
    }
    let children: Vec<usize> = match &objects[index] {
        Object::Integer(_) | Object::Text(_) => Vec::new(),
        Object::Array(children) => children.clone(),
        Object::Dictionary(entries) => entries.iter().flat_map(|&(k, v)| [k, v]).collect(),
    };
    let size = if let Object::Integer(_) | Object::Text(_) = objects[index] {
        (1, 0)
    } else {
        path.insert(index);
        let (mut values, mut height) = (1u128, 0);
        for child in children {
            let (child_values, child_height) = expanded(objects, child, known, path);
            values = values.saturating_add(child_values);
            height = height.max(child_height);
        }
        path.remove(&index);
        (values, height.saturating_add(1))
    };
    known.insert(index, size);
    size
}

/// Which objects an array or a dictionary names.
#[derive(Clone, Copy, Debug)]
enum Names {
    /// Later ones only, so none is named inside itself.
    Later,
    /// Itself too, so only an object naming itself is.
    ItselfToo,
    /// Any, those before it too.
    Any,
}

/// Objects as plist reads them: a dictionary's keys are texts, the last
/// object.
#[hegel::composite]
fn objects(tc: &TestCase) -> Vec<Object> {
    let count = tc.draw(gs::integers::<usize>().min_value(1).max_value(60));
    let names = tc.draw(gs::sampled_from(vec![
        Names::Later,
        Names::ItselfToo,
        Names::Any,
    ]));
    let key = count;
    let mut objects: Vec<Object> = (0..count)
        .map(|k| {
            let kind = tc.draw(gs::integers::<u8>().max_value(3));
            if k + 1 == count || kind == 0 {
                return Object::Integer(tc.draw(gs::integers::<u8>()));
            }
            let later = || {
                gs::integers::<usize>()
                    .min_value(match names {
                        Names::Later => k + 1,
                        Names::ItselfToo => k,
                        Names::Any => 0,
                    })
                    .max_value(count - 1)
            };
            if kind == 3 {
                Object::Dictionary(
                    tc.draw(gs::vecs(later()).max_size(17))
                        .into_iter()
                        .map(|value| (key, value))
                        .collect(),
                )
            } else {
                Object::Array(tc.draw(gs::vecs(later()).max_size(17)))
            }
        })
        .collect();
    objects.push(Object::Text(b'k'));
    objects
}

#[hegel::test]
fn a_binary_list_fits_only_if_it_expands_within_the_limits(tc: TestCase) {
    let objects = tc.draw(objects());
    let (values, depth) = expanded(&objects, 0, &mut HashMap::new(), &mut HashSet::new());
    let within = values <= MOST_VALUES as u128 && depth <= MOST_DEPTH;
    let bytes = binary(&objects);
    assert_eq!(
        Binary::fits(&bytes),
        within,
        "{values} values, {depth} deep"
    );
    assert_eq!(read(&bytes).is_some(), within);
}

/// How many values `value` holds, itself and keys included, and how deep
/// its arrays and dictionaries nest: counted by recursion, as `fits`
/// doesn't.
fn measured(value: &Value) -> (usize, usize) {
    let (keys, children): (usize, Vec<&Value>) = match value {
        Value::Array(array) => (0, array.iter().collect()),
        Value::Dictionary(dictionary) => (dictionary.len(), dictionary.values().collect()),
        _ => return (1, 0),
    };
    (children.into_iter().map(measured)).fold((1 + keys, 1), |(values, depth), (more, deeper)| {
        (values + more, depth.max(deeper + 1))
    })
}

/// How a list is written.
#[derive(Clone, Copy, Debug)]
enum Format {
    Binary,
    Xml,
    /// OpenStep's text, which plist reads too.
    Text,
}

fn written(value: &Value, format: Format) -> Vec<u8> {
    let mut bytes = Vec::new();
    match format {
        Format::Binary => plist::to_writer_binary(&mut bytes, value).unwrap(),
        Format::Xml => plist::to_writer_xml(&mut bytes, value).unwrap(),
        Format::Text => text(value, &mut bytes),
    }
    bytes
}

/// `value` as OpenStep's text: its texts as they are, so only letters
/// and digits. A text ends at a space, `;`, `,` or `)`, not at `=` or
/// `}`, so a key has spaces around its `=`.
fn text(value: &Value, bytes: &mut Vec<u8>) {
    match value {
        Value::Array(array) => {
            bytes.push(b'(');
            for (at, item) in array.iter().enumerate() {
                if at > 0 {
                    bytes.push(b',');
                }
                text(item, bytes);
            }
            bytes.push(b')');
        }
        Value::Dictionary(dictionary) => {
            bytes.push(b'{');
            for (key, item) in dictionary {
                bytes.extend(key.as_bytes());
                bytes.extend(b" = ");
                text(item, bytes);
                bytes.push(b';');
            }
            bytes.push(b'}');
        }
        Value::String(string) => bytes.extend(string.as_bytes()),
        _ => unreachable!("only texts, arrays and dictionaries are written"),
    }
}

/// One level of a nested value: an array or a dictionary of `count`
/// texts, the next level among them at `at`.
struct Level {
    dictionary: bool,
    count: usize,
    at: usize,
}

/// Arrays and dictionaries nested one in the next, from one to past the
/// most deep, as deep as the most and one past it often, among texts that come to about the most values there may
/// be: as many as take the whole to the limit, one past it, or any
/// number up to half as many again.
#[hegel::composite]
fn near_the_limits(tc: &TestCase) -> Value {
    let deep = tc.draw(hegel::one_of!(
        gs::just(MOST_DEPTH),
        gs::just(MOST_DEPTH + 1),
        gs::integers::<usize>()
            .min_value(1)
            .max_value(MOST_DEPTH + 4),
    ));
    let mut levels: Vec<Level> = (0..deep)
        .map(|_| {
            let count = tc.draw(gs::integers::<usize>().max_value(3));
            Level {
                dictionary: tc.draw(gs::booleans()),
                count,
                at: tc.draw(gs::integers::<usize>().max_value(count)),
            }
        })
        .collect();
    // One array holds the rest of the values.
    let big = tc.draw(gs::integers::<usize>().max_value(deep - 1));
    levels[big].dictionary = false;
    let some: usize = (levels.iter().enumerate())
        .map(|(n, level)| {
            let next = usize::from(n + 1 < deep);
            let entries = level.count + next;
            1 + if level.dictionary {
                2 * entries
            } else {
                entries
            } - next
        })
        .sum();
    let rest = tc.draw(hegel::one_of!(
        gs::just(MOST_VALUES - some),
        gs::just(MOST_VALUES + 1 - some),
        gs::integers::<usize>().max_value(MOST_VALUES * 3 / 2 - some),
    ));
    levels[big].count += rest;
    levels[big].at = tc.draw(gs::integers::<usize>().max_value(levels[big].count));
    let mut inner: Option<Value> = None;
    for level in levels.iter().rev() {
        let mut items = vec![Value::from("1"); level.count];
        if let Some(inner) = inner.take() {
            items.insert(level.at, inner);
        }
        inner = Some(if level.dictionary {
            Value::Dictionary(
                (items.into_iter().enumerate())
                    .map(|(n, item)| (format!("k{n}"), item))
                    .collect(),
            )
        } else {
            Value::Array(items)
        });
    }
    inner.unwrap()
}

fn formats() -> impl PrintableGenerator<Format> {
    gs::sampled_from(vec![Format::Binary, Format::Xml, Format::Text])
}

#[hegel::test]
fn whatever_bytes_come_what_is_read_is_within_the_limits(tc: TestCase) {
    let bytes = if tc.draw(gs::booleans()) {
        let mut bytes = if tc.draw(gs::booleans()) {
            b"bplist00".to_vec()
        } else {
            Vec::new()
        };
        bytes.extend(tc.draw(gs::binary().max_size(400)));
        bytes
    } else {
        // A list near the limits, a few of its bytes changed.
        let mut bytes = written(&tc.draw(near_the_limits()), tc.draw(formats()));
        let changes = tc.draw(
            gs::vecs(hegel::tuples!(
                gs::integers::<usize>(),
                gs::integers::<u8>()
            ))
            .max_size(4),
        );
        let length = bytes.len();
        for (at, byte) in changes {
            bytes[at % length] = byte;
        }
        bytes
    };
    if let Some(value) = read(&bytes) {
        let (values, depth) = measured(&value);
        assert!(
            values <= MOST_VALUES && depth <= MOST_DEPTH,
            "{values} values, {depth} deep"
        );
    }
}

#[hegel::test]
fn a_list_in_any_format_is_read_only_within_the_limits(tc: TestCase) {
    let value = tc.draw(near_the_limits());
    let format = tc.draw(formats());
    let bytes = written(&value, format);
    let (values, depth) = measured(&value);
    let within = bytes.len() <= MOST_BYTES && values <= MOST_VALUES && depth <= MOST_DEPTH;
    assert_eq!(
        read(&bytes).is_some(),
        within,
        "{format:?}: {} bytes, {values} values, {depth} deep",
        bytes.len()
    );
}

#[hegel::test]
fn a_list_within_the_limits_reads_back_as_written(tc: TestCase) {
    let value = tc.draw(value());
    let mut bytes = Vec::new();
    if tc.draw(gs::booleans()) {
        plist::to_writer_binary(&mut bytes, &value).unwrap();
    } else {
        plist::to_writer_xml(&mut bytes, &value).unwrap();
    }
    assert_eq!(read(&bytes), Some(value));
}

/// A property list value, three deep at most.
fn value() -> impl PrintableGenerator<Value> {
    let leaf = hegel::one_of!(
        gs::booleans().map(Value::from),
        gs::integers::<i64>().map(Value::from),
        gs::text().max_size(20).map(Value::from),
        gs::binary().max_size(20).map(Value::Data),
    );
    gs::recursive(leaf, |inner| {
        hegel::one_of!(
            gs::vecs(inner.clone()).max_size(4).map(Value::Array),
            gs::vecs(hegel::tuples!(gs::text().max_size(8), inner))
                .max_size(4)
                .map(|entries| Value::Dictionary(entries.into_iter().collect())),
        )
    })
    .max_depth(3)
    .max_leaves(32)
}
