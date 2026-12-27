use hegel::TestCase;
use hegel::generators::{self as gs, Generator};

use super::*;
use crate::ass::Script;

#[hegel::test]
fn any_dialogue_line_gives_text_it_ends_with(tc: TestCase) {
    let line = tc.draw(gs::text());
    assert!(line.ends_with(Dialogue::parse(&line).text));
}

#[hegel::test]
fn any_line_in_any_fields_gives_text_it_ends_with(tc: TestCase) {
    let names = vec![
        "Layer", "Start", "End", "Style", "Name", "MarginL", "MarginR", "MarginV", "Effect",
        "Text", "Other",
    ];
    let format = tc.draw(gs::vecs(gs::sampled_from(names)).max_size(12));
    let script = Script::parse(&format!("[Events]\nFormat: {}", format.join(", ")));
    let line = tc.draw(gs::text());
    assert!(line.ends_with(Dialogue::parse_with_script(&line, &script).text));
}

/// A line as FFmpeg writes it, its ReadOrder and Layer first, or whole as
/// a script has it, `Dialogue:` and its Layer, Start and End first, in
/// some of its script's fields, reads back as written.
#[hegel::test]
fn a_line_written_in_its_scripts_fields_reads_back(tc: TestCase) {
    // Any but a comma, often blanks of any kind.
    let word = || {
        let blanks = gs::vecs(gs::sampled_from(vec![
            ' ', '\t', '\n', '\r', '\u{a0}', '\u{3000}', 'a',
        ]))
        .max_size(6)
        .map(String::from_iter);
        tc.draw(hegel::one_of!(
            gs::from_regex(r"[^,]{0,6}").fullmatch(true),
            blanks
        ))
    };
    // Some of a line's fields, in any order, the text last.
    let mut left = vec!["Style", "Name", "MarginL", "MarginR", "MarginV", "Effect"];
    let mut fields = Vec::new();
    while !left.is_empty() && tc.draw(gs::booleans()) {
        let at = tc.draw(gs::integers::<usize>().max_value(left.len() - 1));
        fields.push(left.remove(at));
    }
    let (style, effect, text) = (word(), word(), tc.draw(gs::text()));
    let margins: [i32; 3] = std::array::from_fn(|_| tc.draw(gs::integers::<i32>()));
    let (read_order, layer) = (
        tc.draw(gs::integers::<i32>()),
        tc.draw(gs::integers::<i32>()),
    );
    let values: Vec<String> = fields
        .iter()
        .map(|field| match *field {
            "Style" => style.clone(),
            "MarginL" => margins[0].to_string(),
            "MarginR" => margins[1].to_string(),
            "MarginV" => margins[2].to_string(),
            "Effect" => effect.clone(),
            _ => word(),
        })
        .collect();
    let script = Script::parse(&format!(
        "[Events]\nFormat: Layer, Start, End, {}Text",
        fields
            .iter()
            .map(|field| format!("{field}, "))
            .collect::<String>()
    ));
    let values: String = values.iter().map(|value| format!("{value},")).collect();
    let whole = tc.draw(gs::booleans());
    let line = if whole {
        format!("Dialogue: {layer},{},{},{values}{text}", word(), word())
    } else {
        format!("{read_order},{layer},{values}{text}")
    };

    let read = Dialogue::parse_with_script(&line, &script);
    let has = |field: &str| fields.contains(&field);
    let margin =
        |at: usize, field: &str| (has(field) && margins[at] != 0).then(|| margins[at] as f32);
    assert_eq!(
        read,
        Dialogue {
            read_order: (!whole).then_some(read_order),
            layer,
            style: if has("Style") { style.trim() } else { "" },
            margins: [
                margin(0, "MarginL"),
                margin(1, "MarginR"),
                margin(2, "MarginV")
            ],
            // Spaces and tabs aside, as libass reads a field.
            effect: if has("Effect") {
                effect.trim_matches([' ', '\t'])
            } else {
                ""
            },
            text: &text,
        }
    );
}
