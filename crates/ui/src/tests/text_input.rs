use gpui::{Entity, TestAppContext, VisualTestContext};

use super::*;
use crate::theme::UiFont;

/// Characters of one to four bytes, and of one or two UTF-16 units:
/// a, é, 中 and 😀.
const WIDE: &str = "aé中😀b";

/// Do something to the input, as its window would.
fn edit<R>(
    cx: &mut VisualTestContext,
    input: &Entity<TextInput>,
    what: impl FnOnce(&mut TextInput, &mut Window, &mut Context<TextInput>) -> R,
) -> R {
    cx.update(|window, cx| input.update(cx, |input, cx| what(input, window, cx)))
}

fn new_input(cx: &mut TestAppContext) -> (Entity<TextInput>, &mut VisualTestContext) {
    let cx = cx.add_empty_window();
    let input = cx.update(|_, cx| cx.new(|cx| TextInput::new("", cx)));
    (input, cx)
}

/// What IME's `setMarkedText:selectedRange:` does.
fn compose(
    cx: &mut VisualTestContext,
    input: &Entity<TextInput>,
    text: &str,
    selected: Range<usize>,
) {
    cx.update(|window, cx| {
        input.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(None, text, Some(selected), window, cx);
        });
    });
}

fn type_text(cx: &mut VisualTestContext, input: &Entity<TextInput>, text: &str) {
    cx.update(|window, cx| {
        input.update(cx, |input, cx| {
            input.replace_text_in_range(None, text, window, cx);
        });
    });
}

fn state(cx: &mut VisualTestContext, input: &Entity<TextInput>) -> (String, Range<usize>) {
    cx.update(|_, cx| {
        let input = input.read(cx);
        (input.content.to_string(), input.selected_range.clone())
    })
}

#[gpui::test]
fn composing_keeps_the_cursor_in_what_is_composed(cx: &mut TestAppContext) {
    let (input, cx) = new_input(cx);
    compose(cx, &input, "n", 1..1);
    assert_eq!(state(cx, &input), ("n".to_owned(), 1..1));
    compose(cx, &input, "ni", 2..2);
    assert_eq!(state(cx, &input), ("ni".to_owned(), 2..2));
    compose(cx, &input, "你", 1..1);
    assert_eq!(state(cx, &input), ("你".to_owned(), 3..3));
    type_text(cx, &input, "你");
    assert_eq!(state(cx, &input), ("你".to_owned(), 3..3));
}

#[gpui::test]
fn deleting_what_is_composed_leaves_the_text_to_type_into(cx: &mut TestAppContext) {
    let (input, cx) = new_input(cx);
    compose(cx, &input, "n", 1..1);
    compose(cx, &input, "ni", 2..2);
    compose(cx, &input, "", 0..0);
    assert_eq!(state(cx, &input), (String::new(), 0..0));
    type_text(cx, &input, "x");
    assert_eq!(state(cx, &input), ("x".to_owned(), 1..1));
}

#[gpui::test]
fn the_selection_counts_within_what_is_composed_after_other_text(cx: &mut TestAppContext) {
    let (input, cx) = new_input(cx);
    type_text(cx, &input, "abc");
    compose(cx, &input, "中", 1..1);
    assert_eq!(state(cx, &input), ("abc中".to_owned(), 6..6));
    compose(cx, &input, "中文", 1..1);
    assert_eq!(state(cx, &input), ("abc中文".to_owned(), 6..6));
    type_text(cx, &input, "中文");
    assert_eq!(state(cx, &input), ("abc中文".to_owned(), 9..9));
}

#[gpui::test]
fn ranges_out_of_the_text_are_kept_in_it(cx: &mut TestAppContext) {
    let (input, cx) = new_input(cx);
    type_text(cx, &input, "aé");
    cx.update(|window, cx| {
        input.update(cx, |input, cx| {
            let mut actual = None;
            // IME may ask for a range backwards.
            let backwards = Range { start: 2, end: 0 };
            let text = input.text_for_range(backwards, &mut actual, window, cx);
            assert_eq!(text.as_deref(), Some("aé"));
            assert_eq!(actual, Some(0..2));
            input.selected_range = 2..9;
            input.replace_text_in_range(None, "!", window, cx);
        });
    });
    assert_eq!(state(cx, &input), ("a!".to_owned(), 2..2));
}

#[test]
fn offsets_go_between_utf16_and_bytes_through_wide_characters() {
    // Where each character starts, in bytes and in UTF-16, and the end.
    let bytes = [0, 1, 3, 6, 10, 11];
    let units = [0, 1, 2, 3, 5, 6];
    for (byte, unit) in bytes.into_iter().zip(units) {
        assert_eq!(utf16_offset(WIDE, byte), unit, "byte {byte}");
        assert_eq!(utf8_offset(WIDE, unit), byte, "unit {unit}");
    }
    // Inside a character, on to its end.
    assert_eq!(utf16_offset(WIDE, 2), 2, "inside é");
    assert_eq!(utf16_offset(WIDE, 7), 5, "inside 😀");
    assert_eq!(utf8_offset(WIDE, 4), 10, "between 😀's surrogates");
    // Past the end, the end.
    assert_eq!(utf16_offset(WIDE, 99), 6);
    assert_eq!(utf8_offset(WIDE, 99), 11);
    assert_eq!(utf16_offset("", 0), 0);
    assert_eq!(utf8_offset("", 5), 0);
}

#[test]
fn ranges_are_kept_in_order_on_characters_and_in_the_text() {
    assert_eq!(within(WIDE, 0..11), 0..11);
    assert_eq!(within(WIDE, Range { start: 6, end: 3 }), 3..6, "backwards");
    assert_eq!(
        within(WIDE, 2..8),
        1..6,
        "inside é and 😀, back to their starts"
    );
    assert_eq!(within(WIDE, 4..99), 3..11);
    assert_eq!(within("", Range { start: 3, end: 1 }), 0..0);
    assert_eq!(utf8_range(WIDE, &(3..5)), 6..10, "😀, in UTF-16");
    assert_eq!(utf8_range(WIDE, &Range { start: 5, end: 3 }), 6..10);
    assert_eq!(utf8_range(WIDE, &(4..4)), 10..10);
    assert_eq!(utf8_range("", &(0..2)), 0..0);
}

#[gpui::test]
fn backspace_and_delete_take_whole_graphemes(cx: &mut TestAppContext) {
    let (input, cx) = new_input(cx);
    // An accent written as a character of its own, a family of three
    // people joined into one emoji, and a CJK character.
    let text = "ae\u{301}👨‍👩‍👧中";
    type_text(cx, &input, text);
    for left in ["ae\u{301}👨‍👩‍👧", "ae\u{301}", "a", "", ""] {
        edit(cx, &input, |input, window, cx| {
            input.backspace(&Backspace, window, cx)
        });
        assert_eq!(state(cx, &input), (left.to_owned(), left.len()..left.len()));
    }
    type_text(cx, &input, text);
    edit(cx, &input, |input, window, cx| {
        input.home(&Home, window, cx)
    });
    for left in ["e\u{301}👨‍👩‍👧中", "👨‍👩‍👧中", "中", "", ""] {
        edit(cx, &input, |input, window, cx| {
            input.delete(&Delete, window, cx)
        });
        assert_eq!(state(cx, &input), (left.to_owned(), 0..0));
    }
}

#[gpui::test]
fn a_selection_turned_round_keeps_its_anchor(cx: &mut TestAppContext) {
    let (input, cx) = new_input(cx);
    // 中 is bytes 2 to 5, 😀 5 to 9; in UTF-16, 2 and 3 to 5.
    type_text(cx, &input, "ab中😀");
    edit(cx, &input, |input, window, cx| {
        input.home(&Home, window, cx);
        input.right(&Right, window, cx);
        input.right(&Right, window, cx);
    });
    let left = |cx: &mut VisualTestContext| {
        edit(cx, &input, |input, window, cx| {
            input.select_left(&SelectLeft, window, cx);
            (input.selected_range.clone(), input.selection_reversed)
        })
    };
    let right = |cx: &mut VisualTestContext| {
        edit(cx, &input, |input, window, cx| {
            input.select_right(&SelectRight, window, cx);
            (input.selected_range.clone(), input.selection_reversed)
        })
    };
    assert_eq!(right(cx), (2..5, false));
    assert_eq!(left(cx), (2..2, false));
    assert_eq!(left(cx), (1..2, true), "past the anchor it turns round");
    let told = edit(cx, &input, |input, window, cx| {
        input.selected_text_range(false, window, cx)
    });
    let told = told.unwrap();
    assert_eq!((told.range, told.reversed), (1..2, true));
    assert_eq!(left(cx), (0..2, true));
    assert_eq!(right(cx), (1..2, true), "the far end moves, not the anchor");
    assert_eq!(right(cx), (2..2, true));
    assert_eq!(right(cx), (2..5, false), "and back again");
    assert_eq!(right(cx), (2..9, false));
    let told = edit(cx, &input, |input, window, cx| {
        input.selected_text_range(false, window, cx)
    });
    assert_eq!(told.unwrap().range, 2..5, "in UTF-16");
    type_text(cx, &input, "x");
    assert_eq!(state(cx, &input), ("abx".to_owned(), 3..3));
}

#[gpui::test]
fn ime_edits_wide_text_by_its_utf16_ranges(cx: &mut TestAppContext) {
    let (input, cx) = new_input(cx);
    // In UTF-16, 中 is 0, 文 1, and 😀 2 to 4.
    type_text(cx, &input, "中文😀");
    edit(cx, &input, |input, window, cx| {
        input.replace_and_mark_text_in_range(Some(2..4), "にほん", Some(1..2), window, cx);
    });
    assert_eq!(state(cx, &input), ("中文にほん".to_owned(), 9..12));
    let (marked, read) = edit(cx, &input, |input, window, cx| {
        let mut actual = None;
        let read = input.text_for_range(2..5, &mut actual, window, cx);
        assert_eq!(actual, Some(2..5));
        (input.marked_text_range(window, cx), read)
    });
    assert_eq!(marked, Some(2..5));
    assert_eq!(read.as_deref(), Some("にほん"));
    // Committing replaces what's composed, wherever the cursor is.
    type_text(cx, &input, "日本");
    assert_eq!(state(cx, &input), ("中文日本".to_owned(), 12..12));
    let marked = edit(cx, &input, |input, window, cx| {
        input.marked_text_range(window, cx)
    });
    assert_eq!(marked, None);

    // A range that starts and ends inside surrogate pairs takes the
    // characters it ends in.
    edit(cx, &input, |input, window, cx| {
        input.set_text("😀😀", cx);
        input.replace_text_in_range(Some(1..3), "a", window, cx);
    });
    assert_eq!(state(cx, &input), ("😀a".to_owned(), 5..5));
}

#[gpui::test]
fn ime_into_empty_text_and_with_empty_text(cx: &mut TestAppContext) {
    let (input, cx) = new_input(cx);
    edit(cx, &input, |input, window, cx| {
        let mut actual = None;
        assert_eq!(
            input
                .text_for_range(0..4, &mut actual, window, cx)
                .as_deref(),
            Some("")
        );
        assert_eq!(actual, Some(0..0));
        input.replace_and_mark_text_in_range(Some(0..0), "", Some(0..0), window, cx);
        assert_eq!(
            input.marked_text_range(window, cx),
            None,
            "nothing is marked"
        );
        input.replace_and_mark_text_in_range(Some(3..7), "😀", None, window, cx);
        assert_eq!(input.marked_text_range(window, cx), Some(0..2));
    });
    assert_eq!(state(cx, &input), ("😀".to_owned(), 4..4));
    edit(cx, &input, |input, window, cx| {
        input.replace_text_in_range(None, "", window, cx);
        input.replace_text_in_range(Some(5..9), "a", window, cx);
    });
    assert_eq!(state(cx, &input), ("a".to_owned(), 1..1));
}

#[gpui::test]
fn ime_is_told_where_wide_characters_are_drawn(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_global(UiFont("Plays Test".into())));
    let (input, cx) = cx.add_window_view(|_, cx| TextInput::new("Search", cx));
    let draw = |cx: &mut VisualTestContext| {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    };
    let field = Bounds::new(point(px(10.), px(20.)), size(px(400.), px(30.)));
    let at = |cx: &mut VisualTestContext, range: Range<usize>| {
        edit(cx, &input, |input, window, cx| {
            input.bounds_for_range(range, field, window, cx)
        })
        .expect("drawn")
    };
    // Empty, its placeholder drawn: the cursor at the start.
    draw(cx);
    let start = at(cx, 0..0);
    assert_eq!(start.size.width, px(0.));
    assert_eq!((start.top(), start.bottom()), (field.top(), field.bottom()));

    // In UTF-16, a is 0, 中 1, and 😀 2 to 4.
    type_text(cx, &input, "a中😀");
    draw(cx);
    let (a, cjk, emoji) = (at(cx, 0..1), at(cx, 1..2), at(cx, 2..4));
    assert_eq!(a.left(), start.left());
    assert!(a.size.width > px(0.) && cjk.size.width > px(0.) && emoji.size.width > px(0.));
    assert_eq!(a.right(), cjk.left());
    assert_eq!(cjk.right(), emoji.left());
    let all = at(cx, 0..4);
    assert_eq!((all.left(), all.right()), (a.left(), emoji.right()));
    assert_eq!(at(cx, Range { start: 4, end: 2 }), emoji, "backwards");
    // Between 😀's surrogates, and past the end: after it.
    for range in [3..3, 9..12] {
        let after = at(cx, range.clone());
        assert_eq!(
            (after.left(), after.size.width),
            (emoji.right(), px(0.)),
            "{range:?}"
        );
    }
}

/// A hidden field's offsets go to its dots, three bytes each, and back,
/// whatever the characters are.
#[test]
fn a_hidden_fields_offsets_go_between_its_text_and_its_dots() {
    // a, é, 中, 😀 and b start at bytes 0, 1, 3, 6 and 10.
    let starts = [0, 1, 3, 6, 10, 11];
    for (dots, &start) in starts.iter().enumerate() {
        assert_eq!(masked_offset(WIDE, start), dots * 3, "{start}");
        assert_eq!(unmasked_offset(WIDE, dots * 3), start, "{dots}");
    }
    // Within é, within a dot and past the end.
    assert_eq!(masked_offset(WIDE, 2), 3);
    assert_eq!(unmasked_offset(WIDE, 4), 1);
    assert_eq!(masked_offset(WIDE, 99), 15);
    assert_eq!(unmasked_offset(WIDE, 99), WIDE.len());
    assert_eq!((masked_offset("", 0), unmasked_offset("", 3)), (0, 0));
}

/// A hidden field shows a dot for each character, its cursor and the
/// places IME is told where they are among the dots, and it copies and
/// cuts nothing.
#[gpui::test]
fn a_hidden_field_shows_dots_and_keeps_its_text_off_the_clipboard(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_global(UiFont("Plays Test".into())));
    let (input, cx) = cx.add_window_view(|_, cx| TextInput::new("Password", cx).masked());
    let draw = |cx: &mut VisualTestContext| {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    };
    type_text(cx, &input, WIDE);
    draw(cx);
    let shown = cx.update(|_, cx| {
        let input = input.read(cx);
        input
            .last_layout
            .as_ref()
            .map(|layout| layout.shown.to_string())
    });
    assert_eq!(shown.as_deref(), Some("•••••"));
    assert_eq!(
        state(cx, &input),
        (WIDE.to_owned(), 11..11),
        "the text is kept"
    );

    let field = Bounds::new(point(px(10.), px(20.)), size(px(400.), px(30.)));
    let at = |cx: &mut VisualTestContext, range: Range<usize>| {
        edit(cx, &input, |input, window, cx| {
            input.bounds_for_range(range, field, window, cx)
        })
        .expect("drawn")
    };
    // In UTF-16, 中 is 2 and 😀 3 to 5: each a dot as wide as a's.
    let (a, cjk, emoji) = (at(cx, 0..1), at(cx, 2..3), at(cx, 3..5));
    let close = |x: Pixels, y: Pixels| (x - y).abs() < px(0.01);
    assert!(a.size.width > px(0.));
    assert!(close(cjk.size.width, a.size.width) && close(emoji.size.width, a.size.width));
    assert!(close(cjk.left(), a.left() + a.size.width * 2.));
    // Halfway into the fourth dot, as it was drawn.
    let index = edit(cx, &input, |input, window, cx| {
        let drawn = input.last_bounds.expect("drawn");
        let x = drawn.left() + a.size.width * 3.5;
        input.character_index_for_point(point(x, drawn.top()), window, cx)
    });
    assert_eq!(index, Some(3), "😀, as UTF-16 counts");

    cx.write_to_clipboard(ClipboardItem::new_string("before".into()));
    edit(cx, &input, |input, window, cx| {
        input.select_all(&SelectAll, window, cx);
        input.copy(&Copy, window, cx);
        input.cut(&Cut, window, cx);
    });
    let clipboard = cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(clipboard.as_deref(), Some("before"));
    assert_eq!(state(cx, &input).0, WIDE, "nothing cut");
}

/// It says its text changed when typed, deleted, composed or set; not when
/// only the cursor or the selection moved.
#[gpui::test]
fn says_when_its_text_changes_not_its_cursor(cx: &mut TestAppContext) {
    let (input, cx) = new_input(cx);
    let edits = std::rc::Rc::new(std::cell::Cell::new(0));
    let counted = edits.clone();
    let _edited = cx.update(|_, cx| {
        cx.subscribe(&input, move |_, _: &Edited, _| {
            counted.set(counted.get() + 1)
        })
    });
    type_text(cx, &input, "abc");
    assert_eq!(edits.get(), 1);
    edit(cx, &input, |input, window, cx| {
        input.left(&Left, window, cx);
        input.right(&Right, window, cx);
        input.home(&Home, window, cx);
        input.end(&End, window, cx);
        input.select_left(&SelectLeft, window, cx);
        input.select_right(&SelectRight, window, cx);
        input.select_all(&SelectAll, window, cx);
    });
    assert_eq!(edits.get(), 1, "moving and selecting aren't edits");
    edit(cx, &input, |input, window, cx| {
        input.backspace(&Backspace, window, cx)
    });
    assert_eq!(edits.get(), 2);
    compose(cx, &input, "n", 1..1);
    assert_eq!(edits.get(), 3);
    edit(cx, &input, |input, _, cx| input.set_text("set", cx));
    assert_eq!(edits.get(), 4);
}

/// A field drawn in a window of its own, in the test font, focused, with
/// its keys bound: of `rows` lines, or of one.
fn drawn_input(
    cx: &mut TestAppContext,
    rows: Option<usize>,
) -> (Entity<TextInput>, &mut VisualTestContext) {
    cx.update(|cx| {
        cx.set_global(UiFont("Plays Test".into()));
        bind_keys(cx);
    });
    let (input, cx) = cx.add_window_view(|_, cx| {
        let mut input = TextInput::new("", cx);
        input.set_rows(rows.unwrap_or(1), cx);
        input
    });
    cx.update(|window, cx| window.focus(&input.focus_handle(cx)));
    draw(cx);
    (input, cx)
}

/// Draw it again.
fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
}

#[gpui::test]
fn return_breaks_a_line_in_a_field_of_several(cx: &mut TestAppContext) {
    let (input, cx) = drawn_input(cx, Some(3));
    cx.simulate_input("ab");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("cd");
    assert_eq!(state(cx, &input), ("ab\ncd".to_owned(), 5..5));
}

#[gpui::test]
fn a_field_of_one_line_takes_no_line_break_typed_or_pasted(cx: &mut TestAppContext) {
    let (input, cx) = drawn_input(cx, None);
    cx.simulate_input("ab");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("cd");
    assert_eq!(state(cx, &input), ("abcd".to_owned(), 4..4));
    cx.write_to_clipboard(ClipboardItem::new_string("\ne\n".into()));
    cx.simulate_keystrokes("secondary-v");
    assert_eq!(
        state(cx, &input),
        ("abcde".to_owned(), 5..5),
        "a line pasted goes in without its breaks"
    );
    cx.write_to_clipboard(ClipboardItem::new_string(" f\r\n\n g \rh\n".into()));
    cx.simulate_keystrokes("secondary-v");
    assert_eq!(
        state(cx, &input),
        ("abcdef g h".to_owned(), 10..10),
        "lines pasted go in a space apart"
    );
}

#[gpui::test]
fn a_field_of_one_line_takes_no_line_break_set_or_composed(cx: &mut TestAppContext) {
    let (input, cx) = drawn_input(cx, None);
    let set = |text: &'static str, cx: &mut VisualTestContext| {
        edit(cx, &input, |input, _, cx| input.set_text(text, cx));
        state(cx, &input)
    };
    assert_eq!(set("one\ntwo\r\n", cx), ("one two".to_owned(), 0..7));
    assert_eq!(set(" as it is ", cx), (" as it is ".to_owned(), 0..10));

    edit(cx, &input, |input, _, cx| input.set_text("", cx));
    compose(cx, &input, "a\né\r\nb", 2..6);
    assert_eq!(
        state(cx, &input),
        ("aéb".to_owned(), 1..4),
        "what's selected is what was, without the breaks"
    );
}

/// The breaks of lines set or composed in a field of several are kept, each
/// as it's typed there.
#[gpui::test]
fn a_field_of_several_lines_keeps_the_breaks_set_or_composed(cx: &mut TestAppContext) {
    let (input, cx) = drawn_input(cx, Some(3));
    edit(cx, &input, |input, _, cx| {
        input.set_text("one\r\n two\r", cx)
    });
    assert_eq!(state(cx, &input), ("one\n two\n".to_owned(), 0..9));
    edit(cx, &input, |input, _, cx| input.set_text("", cx));
    compose(cx, &input, "a\r\nb", 3..4);
    assert_eq!(state(cx, &input), ("a\nb".to_owned(), 2..3));
}

#[test]
fn lines_made_one_are_trimmed_and_a_space_apart_without_empty_ones() {
    assert_eq!(one_line("https://a.example/x"), "https://a.example/x");
    assert_eq!(one_line("  a b  \n"), "a b", "spaces inside a line kept");
    assert_eq!(one_line("a\nb\r\nc\rd"), "a b c d");
    assert_eq!(one_line("\n a \r\n\r\n\t\n b \n"), "a b");
    assert_eq!(one_line(" \n\r\n "), "");
    assert_eq!(one_line(""), "");
}

#[gpui::test]
fn lines_pasted_in_a_field_of_several_keep_their_breaks(cx: &mut TestAppContext) {
    let (input, cx) = drawn_input(cx, Some(3));
    cx.write_to_clipboard(ClipboardItem::new_string("a\r\nb\rc\n".into()));
    cx.simulate_keystrokes("secondary-v");
    assert_eq!(state(cx, &input), ("a\nb\nc\n".to_owned(), 6..6));
}

/// Up and Down, with and without Shift, Home and End, and ⌘ with Up or
/// Down, from the end of "aaaa", "aa", "aaaa".
fn moves_between_lines(cx: &mut VisualTestContext, input: &Entity<TextInput>) {
    let cursor = |cx: &mut VisualTestContext| state(cx, input).1;
    let press = |cx: &mut VisualTestContext, key: &str| {
        cx.simulate_keystrokes(key);
        cursor(cx)
    };
    assert_eq!(cursor(cx), 12..12);
    assert_eq!(press(cx, "up"), 7..7, "no further than the shorter line");
    assert_eq!(press(cx, "up"), 2..2, "as far across as it was");
    assert_eq!(press(cx, "up"), 0..0, "above the first line, its start");
    assert_eq!(press(cx, "down"), 5..5);
    assert_eq!(press(cx, "down"), 8..8);
    assert_eq!(press(cx, "down"), 12..12, "below the last line, its end");
    assert_eq!(press(cx, "shift-up"), 7..12);
    assert_eq!(press(cx, "shift-up"), 2..12);
    assert_eq!(press(cx, "down"), 12..12, "from the selection's end");
    assert_eq!(press(cx, "shift-up shift-up"), 2..12);
    assert_eq!(press(cx, "up"), 0..0, "from the selection's start");
    assert_eq!(press(cx, "down end"), 7..7, "the end of its own line");
    assert_eq!(press(cx, "home"), 5..5, "the start of its own line");
    assert_eq!(press(cx, "secondary-down"), 12..12);
    assert_eq!(press(cx, "secondary-up"), 0..0);
}

#[gpui::test]
fn up_and_down_move_between_lines_as_they_were_drawn(cx: &mut TestAppContext) {
    let (input, cx) = drawn_input(cx, Some(3));
    type_text(cx, &input, "aaaa\naa\naaaa");
    draw(cx);
    moves_between_lines(cx, &input);
}

#[gpui::test]
fn up_and_down_go_by_characters_across_lines_not_drawn_yet(cx: &mut TestAppContext) {
    let (input, cx) = new_input(cx);
    let vertically = |cx: &mut VisualTestContext, text: &str, from: usize, by: isize| {
        edit(cx, &input, |input, window, cx| {
            input.rows = 3;
            input.selected_range = 0..input.content.len();
            input.replace_text_in_range(None, text, window, cx);
            input.vertically(from, by)
        })
    };
    assert_eq!(vertically(cx, "aaaa\naa\naaaa", 12, -1), 7);
    assert_eq!(vertically(cx, "aaaa\naa\naaaa", 7, -1), 2);
    assert_eq!(vertically(cx, "aaaa\naa\naaaa", 2, -1), 0);
    assert_eq!(vertically(cx, "aaaa\naa\naaaa", 0, 1), 5);
    assert_eq!(vertically(cx, "aaaa\naa\naaaa", 8, 1), 12);
    // é is two bytes: three characters across is after the a after it.
    assert_eq!(vertically(cx, "aéa\nbbbb", 8, -1), 4);
    assert_eq!(
        vertically(cx, "aéa\nbbbb", 2, 1),
        6,
        "from é's middle, as from its start"
    );
}

gpui::actions!(text_input_test, [Above]);

/// What a field is in, which takes Up itself where the field doesn't, as
/// the palette's list does: how many times it has.
struct Holder {
    input: Entity<TextInput>,
    ups: usize,
}

impl Render for Holder {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .key_context("Holder")
            .on_action(cx.listener(|this, _: &Above, _, _| this.ups += 1))
            .child(self.input.clone())
    }
}

/// How many times Up goes past a field, of `rows` lines or of one, to
/// what it's in, pressed twice.
fn ups_past(cx: &mut TestAppContext, rows: Option<usize>) -> usize {
    cx.update(|cx| {
        cx.set_global(UiFont("Plays Test".into()));
        bind_keys(cx);
        cx.bind_keys([KeyBinding::new("up", Above, Some("Holder"))]);
    });
    let (holder, cx) = cx.add_window_view(|_, cx| {
        let input = cx.new(|cx| {
            let mut input = TextInput::new("", cx);
            input.set_rows(rows.unwrap_or(1), cx);
            input
        });
        Holder { input, ups: 0 }
    });
    let input = cx.update(|_, cx| holder.read(cx).input.clone());
    cx.update(|window, cx| window.focus(&input.focus_handle(cx)));
    draw(cx);
    type_text(cx, &input, "a\nb");
    cx.simulate_keystrokes("up up");
    cx.update(|_, cx| holder.read(cx).ups)
}

#[gpui::test]
fn up_goes_past_a_field_of_one_line_to_what_it_is_in(cx: &mut TestAppContext) {
    assert_eq!(ups_past(cx, None), 2);
}

#[gpui::test]
fn a_field_of_several_lines_takes_up_itself(cx: &mut TestAppContext) {
    assert_eq!(ups_past(cx, Some(2)), 0);
}

#[gpui::test]
fn its_lines_scroll_to_the_cursor_and_by_the_wheel(cx: &mut TestAppContext) {
    let (input, cx) = drawn_input(cx, Some(2));
    type_text(cx, &input, "a\nb\nc\nd");
    draw(cx);
    let (line, field) = cx.update(|_, cx| {
        let input = input.read(cx);
        let layout = input.last_layout.as_ref().expect("drawn");
        (layout.line_height, input.last_bounds.expect("drawn"))
    });
    let scrolled = |cx: &mut VisualTestContext| cx.update(|_, cx| input.read(cx).scrolled());
    assert_eq!(field.size.height, line * 2., "two lines high");
    assert_eq!(
        scrolled(cx),
        line * 2.,
        "down to the cursor, on the last line"
    );

    cx.simulate_keystrokes("secondary-up");
    draw(cx);
    assert_eq!(scrolled(cx), px(0.), "up to it");

    let wheel = |cx: &mut VisualTestContext, by: Pixels| {
        cx.simulate_event(ScrollWheelEvent {
            position: field.center(),
            delta: gpui::ScrollDelta::Pixels(point(px(0.), -by)),
            modifiers: gpui::Modifiers::none(),
            ..ScrollWheelEvent::default()
        });
        draw(cx);
    };
    wheel(cx, line * 1.5);
    assert_eq!(scrolled(cx), line * 1.5);
    assert_eq!(state(cx, &input).1, 0..0, "the cursor stays");
    wheel(cx, line * 10.);
    assert_eq!(scrolled(cx), line * 2., "no further than its last line");

    // Its top line in sight is its third.
    let at = point(field.left() + px(1.), field.top() + line * 0.5);
    cx.simulate_click(at, gpui::Modifiers::none());
    assert_eq!(state(cx, &input).1, 4..4);
    let ime = edit(cx, &input, |input, window, cx| {
        input.character_index_for_point(point(field.left(), field.top() + line * 1.5), window, cx)
    });
    assert_eq!(ime, Some(6), "the fourth line, d");
}

/// The key that moves by a word, with an arrow.
const BY_WORD: &str = if cfg!(target_os = "macos") {
    "alt"
} else {
    "ctrl"
};

/// Press `key` with `BY_WORD`: what's selected then.
fn by_word(cx: &mut VisualTestContext, input: &Entity<TextInput>, key: &str) -> Range<usize> {
    cx.simulate_keystrokes(&format!("{BY_WORD}-{key}"));
    state(cx, input).1
}

#[gpui::test]
fn keys_move_select_and_erase_by_words(cx: &mut TestAppContext) {
    let (input, cx) = drawn_input(cx, None);
    type_text(cx, &input, "one two, three");
    assert_eq!(by_word(cx, &input, "left"), 9..9);
    assert_eq!(by_word(cx, &input, "left"), 4..4);
    assert_eq!(by_word(cx, &input, "right"), 7..7);
    assert_eq!(by_word(cx, &input, "shift-right"), 7..14);
    assert_eq!(by_word(cx, &input, "shift-left"), 7..9);
    cx.simulate_keystrokes("right");
    by_word(cx, &input, "backspace");
    assert_eq!(state(cx, &input), ("one three".to_owned(), 4..4));
    by_word(cx, &input, "delete");
    assert_eq!(state(cx, &input), ("one ".to_owned(), 4..4));
    by_word(cx, &input, "delete");
    assert_eq!(state(cx, &input).0, "one ", "nothing after it to erase");
}

#[gpui::test]
fn keys_select_to_the_ends_of_the_line_and_of_the_text(cx: &mut TestAppContext) {
    let (input, cx) = drawn_input(cx, Some(3));
    type_text(cx, &input, "one\ntwo\nthree");
    cx.simulate_keystrokes("up left");
    assert_eq!(state(cx, &input).1, 6..6);
    cx.simulate_keystrokes("shift-home");
    assert_eq!(state(cx, &input).1, 4..6);
    cx.simulate_keystrokes("right shift-end");
    assert_eq!(state(cx, &input).1, 6..7);
    cx.simulate_keystrokes("left secondary-shift-up");
    assert_eq!(state(cx, &input).1, 0..6);
    cx.simulate_keystrokes("right secondary-shift-down");
    assert_eq!(state(cx, &input).1, 6..13);
}

#[gpui::test]
fn erasing_to_the_start_of_a_line_takes_its_break_once_there(cx: &mut TestAppContext) {
    let (input, cx) = drawn_input(cx, Some(3));
    type_text(cx, &input, "one\ntwo");
    let erase = |cx: &mut VisualTestContext| {
        edit(cx, &input, |input, window, cx| {
            input.delete_to_home(&DeleteToHome, window, cx)
        });
        state(cx, &input)
    };
    assert_eq!(erase(cx), ("one\n".to_owned(), 4..4));
    assert_eq!(erase(cx), ("one".to_owned(), 3..3));
    assert_eq!(erase(cx), (String::new(), 0..0));
    assert_eq!(erase(cx), (String::new(), 0..0), "nothing left");
}

#[gpui::test]
fn what_is_typed_erased_and_pasted_is_undone_and_done_again(cx: &mut TestAppContext) {
    let (input, cx) = drawn_input(cx, None);
    let press = |cx: &mut VisualTestContext, keys: &str| {
        cx.simulate_keystrokes(keys);
        state(cx, &input).0
    };
    cx.simulate_input("abcd");
    assert_eq!(press(cx, "backspace backspace"), "ab");
    cx.write_to_clipboard(ClipboardItem::new_string("xyz".into()));
    assert_eq!(press(cx, "secondary-v"), "abxyz");

    assert_eq!(press(cx, "secondary-z"), "ab");
    assert_eq!(press(cx, "secondary-z"), "abcd", "both erased, together");
    assert_eq!(press(cx, "secondary-z"), "", "all typed, together");
    assert_eq!(press(cx, "secondary-z"), "", "nothing before that");
    assert_eq!(press(cx, "secondary-shift-z"), "abcd");
    assert_eq!(press(cx, "secondary-shift-z secondary-shift-z"), "abxyz");
    assert_eq!(press(cx, "secondary-shift-z"), "abxyz", "nothing after");
}

#[gpui::test]
fn a_selection_typed_over_is_back_selected_once_undone(cx: &mut TestAppContext) {
    let (input, cx) = drawn_input(cx, None);
    type_text(cx, &input, "abc");
    cx.simulate_keystrokes("shift-left shift-left");
    cx.simulate_input("xy");
    assert_eq!(state(cx, &input).0, "axy");
    cx.simulate_keystrokes("secondary-z");
    cx.simulate_keystrokes("secondary-z");
    assert_eq!(state(cx, &input), ("abc".to_owned(), 1..3));
}

#[gpui::test]
fn what_is_composed_is_undone_as_one(cx: &mut TestAppContext) {
    let (input, cx) = drawn_input(cx, None);
    type_text(cx, &input, "ab");
    compose(cx, &input, "n", 1..1);
    compose(cx, &input, "ni", 2..2);
    type_text(cx, &input, "你");
    assert_eq!(state(cx, &input).0, "ab你");
    cx.simulate_keystrokes("secondary-z");
    assert_eq!(state(cx, &input), ("ab".to_owned(), 2..2));
}

#[gpui::test]
fn text_set_or_hidden_is_not_brought_back_by_undoing(cx: &mut TestAppContext) {
    let (input, cx) = drawn_input(cx, None);
    type_text(cx, &input, "typed");
    edit(cx, &input, |input, _, cx| input.set_text("set", cx));
    cx.simulate_keystrokes("secondary-z");
    assert_eq!(state(cx, &input).0, "set");

    edit(cx, &input, |input, _, cx| {
        input.set_text("", cx);
        input.masked = true;
    });
    type_text(cx, &input, "secret");
    edit(cx, &input, |input, _, cx| input.rewrite("", cx));
    cx.simulate_keystrokes("secondary-z");
    assert_eq!(state(cx, &input).0, "", "a password stays gone");
}

#[gpui::test]
fn a_hidden_field_does_not_tell_where_its_words_are(cx: &mut TestAppContext) {
    let (input, cx) = drawn_input(cx, None);
    type_text(cx, &input, "one two three");
    edit(cx, &input, |input, _, _| input.masked = true);
    draw(cx);
    assert_eq!(by_word(cx, &input, "left"), 0..0);
    assert_eq!(by_word(cx, &input, "right"), 13..13);
    click_times(cx, &input, 1, 2);
    assert_eq!(state(cx, &input).1, 0..13, "all of it, clicked twice");
}

/// Click the third character's start on line `line` (from 0) of what it
/// shows, `times` over, then drag a little.
fn click_times(cx: &mut VisualTestContext, input: &Entity<TextInput>, line: usize, times: usize) {
    let at = cx.update(|_, cx| {
        let input = input.read(cx);
        let layout = input.last_layout.as_ref().expect("drawn");
        let bounds = input.last_bounds.expect("drawn");
        let line = line.min(layout.lines.len() - 1);
        let across = layout.lines[line].1.x_for_index(2);
        bounds.origin + point(across, layout.line_height * (line as f32 + 0.5))
    });
    cx.simulate_event(MouseDownEvent {
        position: at,
        modifiers: gpui::Modifiers::none(),
        button: MouseButton::Left,
        click_count: times,
        first_mouse: false,
    });
    cx.simulate_mouse_move(
        at + point(px(3.), px(0.)),
        MouseButton::Left,
        gpui::Modifiers::none(),
    );
    cx.simulate_event(MouseUpEvent {
        position: at,
        modifiers: gpui::Modifiers::none(),
        button: MouseButton::Left,
        click_count: times,
    });
}

#[gpui::test]
fn two_clicks_select_a_word_and_three_its_line(cx: &mut TestAppContext) {
    let (input, cx) = drawn_input(cx, Some(3));
    type_text(cx, &input, "one two\nthree four");
    draw(cx);
    click_times(cx, &input, 1, 2);
    assert_eq!(state(cx, &input).1, 8..13);
    click_times(cx, &input, 1, 3);
    assert_eq!(state(cx, &input).1, 8..18, "without its line break");
}

#[gpui::test]
fn a_field_goes_from_one_line_to_several_and_back(cx: &mut TestAppContext) {
    let (input, cx) = drawn_input(cx, None);
    let height = |cx: &mut VisualTestContext| {
        draw(cx);
        cx.update(|_, cx| input.read(cx).last_bounds.expect("drawn").size.height)
    };
    type_text(cx, &input, "one");
    let line = height(cx);
    edit(cx, &input, |input, _, cx| input.set_rows(4, cx));
    assert_eq!(height(cx), line * 4.);
    assert_eq!(state(cx, &input), ("one".to_owned(), 3..3), "as it was");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("two");
    assert_eq!(state(cx, &input).0, "one\ntwo");

    edit(cx, &input, |input, _, cx| input.set_rows(1, cx));
    assert_eq!(height(cx), line);
    assert_eq!(state(cx, &input), ("one two".to_owned(), 7..7));
    cx.simulate_keystrokes("secondary-z");
    assert_eq!(state(cx, &input).0, "one two", "no lines undone back in");
}

#[gpui::test]
fn text_put_in_from_outside_is_an_edit_like_a_paste(cx: &mut TestAppContext) {
    let (input, cx) = drawn_input(cx, Some(3));
    type_text(cx, &input, "one\ntwo three");
    cx.simulate_keystrokes("shift-left shift-left");
    let before = cx.update(|_, cx| input.read(cx).line_before().to_owned());
    assert_eq!(before, "two thr", "before what's selected, on its line");
    edit(cx, &input, |input, _, cx| input.insert("x\r\ny", cx));
    assert_eq!(state(cx, &input), ("one\ntwo thrx\ny".to_owned(), 14..14));
    edit(cx, &input, |input, _, cx| input.rewrite("all", cx));
    assert_eq!(state(cx, &input), ("all".to_owned(), 3..3));
    cx.simulate_keystrokes("secondary-z secondary-z");
    assert_eq!(state(cx, &input), ("one\ntwo three".to_owned(), 11..13));
}
