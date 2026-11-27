use hegel::TestCase;
use hegel::generators as gs;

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
    assert!(line.ends_with(Dialogue::of(&line, &script).text));
}

#[hegel::test]
fn a_line_written_in_its_scripts_fields_reads_back(tc: TestCase) {
    let word = || {
        let letters = gs::vecs(gs::sampled_from(vec!['a', 'B', '7', ' ', '*'])).max_size(6);
        tc.draw(letters).into_iter().collect::<String>()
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
    let line = format!(
        "{read_order},{layer},{}{text}",
        values
            .iter()
            .map(|value| format!("{value},"))
            .collect::<String>()
    );

    let read = Dialogue::of(&line, &script);
    let has = |field: &str| fields.contains(&field);
    let margin =
        |at: usize, field: &str| (has(field) && margins[at] != 0).then(|| margins[at] as f32);
    assert_eq!(
        read,
        Dialogue {
            read_order: Some(read_order),
            layer,
            style: if has("Style") { style.trim() } else { "" },
            margins: [
                margin(0, "MarginL"),
                margin(1, "MarginR"),
                margin(2, "MarginV")
            ],
            effect: if has("Effect") { effect.trim() } else { "" },
            text: &text,
        }
    );
}
