use super::*;

fn line(settings: &str) -> Option<Line> {
    CueBox::of(settings).expect(settings).line
}

fn across(settings: &str) -> Option<(f32, f32)> {
    CueBox::of(settings).expect(settings).across
}

#[track_caller]
fn near(seen: Option<(f32, f32)>, expected: (f32, f32)) {
    let (left, width) = seen.expect("placed across");
    assert!(
        (left - expected.0).abs() < 1e-5 && (width - expected.1).abs() < 1e-5,
        "{seen:?}, not {expected:?}"
    );
}

#[test]
fn a_line_is_rows_from_the_top_or_bottom_or_a_share_of_the_way_down() {
    assert_eq!(line("line:0"), Some(Line::Rows(0)));
    assert_eq!(line("line:12"), Some(Line::Rows(12)));
    assert_eq!(line("line:-1"), Some(Line::Rows(-1)));
    // Rounded, as the spec rounds it; a row's own alignment passed over.
    assert_eq!(line("line:2.4"), Some(Line::Rows(2)));
    assert_eq!(line("line:2.5"), Some(Line::Rows(3)));
    assert_eq!(line("line:-1.5"), Some(Line::Rows(-1)));
    assert_eq!(line("line:3,end"), Some(Line::Rows(3)));
    let share = |at, anchor| Some(Line::Share { at, anchor });
    assert_eq!(line("line:10%"), share(0.1, Anchor::Start));
    assert_eq!(line("line:50%,center"), share(0.5, Anchor::Center));
    assert_eq!(line("align:start line:100%,end"), share(1.0, Anchor::End));
    assert_eq!(line("line:auto"), None);
    // The last that reads.
    assert_eq!(line("line:0 line:-1"), Some(Line::Rows(-1)));
    assert_eq!(line("line:3 line:auto"), None);
    assert_eq!(line("line:3 line:x"), Some(Line::Rows(3)));
}

#[test]
fn a_box_goes_where_its_position_and_size_say_as_wide_as_fits() {
    // Its middle at 10%, as wide as fits about it.
    near(across("position:10%"), (0.0, 0.2));
    near(across("position:10%,line-left size:50%"), (0.1, 0.5));
    near(across("position:90%,line-right size:50%"), (0.4, 0.5));
    near(across("position:90%,line-left"), (0.9, 0.1));
    // Its position by its alignment, where it has none.
    near(across("size:50%"), (0.25, 0.5));
    near(across("align:left size:50%"), (0.0, 0.5));
    near(across("align:start size:50%"), (0.0, 0.5));
    near(across("align:end size:30%"), (0.7, 0.3));
    near(across("align:right position:80%"), (0.0, 0.8));
    near(across("position:auto,line-right size:40%"), (0.1, 0.4));
    // As wide as text is otherwise, its alignment still read.
    let left = CueBox::of("align:start").unwrap();
    assert_eq!((left.across, left.align), (None, Align::Left));
    assert_eq!(CueBox::of("align:end").unwrap().align, Align::Right);
    assert_eq!(
        CueBox::of("align:center line:0").unwrap().align,
        Align::Center
    );
}

#[test]
fn settings_that_dont_read_are_passed_over() {
    for settings in [
        "",
        "vertical:rl",
        "region:fred",
        "line:",
        "line:x%",
        "line:101%",
        "line:-5%",
        "line:5,middle",
        "line:1-2",
        "line:--1",
        "line:1e2",
        "line:.5",
        "line:5.",
        "line:inf",
        "position:",
        "position:50",
        "position:50%,left",
        "position:150%",
        "size:abc",
        "size:50",
        "align:middle",
        "line 0",
    ] {
        assert_eq!(CueBox::of(settings), None, "{settings:?}");
    }
}

#[test]
fn a_box_is_written_as_the_settings_that_place_it() {
    for (settings, written) in [
        (
            "line:12 position:10%,line-left size:50% align:start",
            " line:12 position:10%,line-left size:50% align:left",
        ),
        (
            "line:33.333%,center size:40% align:end",
            " line:33.333%,center position:60%,line-left size:40% align:right",
        ),
        ("line:-1", " line:-1"),
        ("line:auto", ""),
    ] {
        let placed = CueBox::of(settings).unwrap();
        assert_eq!(placed.to_string(), written, "{settings:?}");
        assert_eq!(CueBox::of(written).unwrap_or(placed), placed, "{written:?}");
    }
}
