use std::collections::HashMap;

use hegel::TestCase;
use hegel::generators::{self as gs, Generator, PrintableGenerator};

use super::tests::{Object, binary};
use super::*;

/// How many values object `index` expands to and how deep it nests, as
/// plist reads it: each array and dictionary again wherever it's named.
fn expanded(
    objects: &[Object],
    index: usize,
    known: &mut HashMap<usize, (u128, usize)>,
) -> (u128, usize) {
    if let Some(&size) = known.get(&index) {
        return size;
    }
    let children: Vec<usize> = match &objects[index] {
        Object::Integer(_) | Object::Text(_) => Vec::new(),
        Object::Array(children) => children.clone(),
        Object::Dictionary(entries) => entries.iter().flat_map(|&(k, v)| [k, v]).collect(),
    };
    let size = if let Object::Integer(_) | Object::Text(_) = objects[index] {
        (1, 0)
    } else {
        let (mut values, mut height) = (1u128, 0);
        for child in children {
            let (child_values, child_height) = expanded(objects, child, known);
            values = values.saturating_add(child_values);
            height = height.max(child_height);
        }
        (values, height + 1)
    };
    known.insert(index, size);
    size
}

/// Objects that name only later ones, so none names itself, as plist
/// reads them: a dictionary's keys are texts, the last object.
#[hegel::composite]
fn objects(tc: &TestCase) -> Vec<Object> {
    let count = tc.draw(gs::integers::<usize>().min_value(1).max_value(60));
    let key = count;
    let mut objects: Vec<Object> = (0..count)
        .map(|k| {
            let kind = tc.draw(gs::integers::<u8>().max_value(3));
            if k + 1 == count || kind == 0 {
                return Object::Integer(tc.draw(gs::integers::<u8>()));
            }
            let later = || {
                gs::integers::<usize>()
                    .min_value(k + 1)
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
    let (values, depth) = expanded(&objects, 0, &mut HashMap::new());
    let within = values <= MOST_VALUES as u128 && depth <= MOST_DEPTH;
    let bytes = binary(&objects);
    assert_eq!(
        Binary::fits(&bytes),
        within,
        "{values} values, {depth} deep"
    );
    assert_eq!(read(&bytes).is_some(), within);
}

#[hegel::test]
fn whatever_bytes_come_what_is_read_is_within_the_limits(tc: TestCase) {
    let mut bytes = if tc.draw(gs::booleans()) {
        b"bplist00".to_vec()
    } else {
        Vec::new()
    };
    bytes.extend(tc.draw(gs::binary().max_size(400)));
    if let Some(value) = read(&bytes) {
        assert!(fits(&value));
    }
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
