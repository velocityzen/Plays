use super::*;

#[test]
fn a_family_is_the_first_named_quoted_or_not_a_generic_one_none() {
    let generic = ["serif", "monospace"];
    for (value, first) in [
        ("Arial", Some(Some("Arial"))),
        (" Arial , serif", Some(Some("Arial"))),
        ("\"Times New Roman\", serif", Some(Some("Times New Roman"))),
        ("'Courier', monospace", Some(Some("Courier"))),
        ("\"Mismatched'", Some(Some("\"Mismatched'"))),
        ("serif, Arial", Some(None)),
        ("monospace", Some(None)),
        ("Serif", Some(Some("Serif"))),
        ("'serif'", Some(Some("serif"))),
        ("", None),
        (" , Arial", None),
        ("\"\"", None),
    ] {
        assert_eq!(family(value, &generic), first, "{value}");
    }
}

#[test]
fn a_quoted_family_holds_its_commas_one_not_closed_ends_at_the_first() {
    let generic = ["serif"];
    for (value, first) in [
        ("\"Foo, Bar\", serif", Some(Some("Foo, Bar"))),
        (" 'A,B' ", Some(Some("A,B"))),
        ("\"Foo, Bar\"", Some(Some("Foo, Bar"))),
        ("\",\", serif", Some(Some(","))),
        ("'serif, x', Arial", Some(Some("serif, x"))),
        ("\"Foo, Bar", Some(Some("\"Foo"))),
        ("\"Foo, Bar' , serif", Some(Some("\"Foo"))),
    ] {
        assert_eq!(family(value, &generic), first, "{value}");
    }
}

#[test]
fn hex_colours_are_three_or_four_digits_each_twice_or_six_or_eight() {
    for (digits, read) in [
        ("f00", Some((0xFF_00_00, 0xFF))),
        ("F0A8", Some((0xFF_00_AA, 0x88))),
        ("00ff00", Some((0x00_FF_00, 0xFF))),
        ("0000ff80", Some((0x00_00_FF, 0x80))),
        ("abcdef12", Some((0xAB_CD_EF, 0x12))),
        ("", None),
        ("f", None),
        ("ff", None),
        ("fffff", None),
        ("fffffff", None),
        ("fffffffff", None),
        ("+fff", None),
        ("gg0000", None),
    ] {
        assert_eq!(hex(digits), read, "{digits}");
    }
}

#[test]
fn a_functions_arguments_are_between_its_parentheses_its_name_in_any_case() {
    assert_eq!(arguments("rgb(1,2,3)", "rgb"), Some("1,2,3"));
    assert_eq!(arguments("RGBA( 1 2 3 )", "rgba"), Some(" 1 2 3 "));
    assert_eq!(arguments("rgb()", "rgb"), Some(""));
    assert_eq!(arguments("rgba(1,2,3,4)", "rgb"), None);
    assert_eq!(arguments("rgb (1,2,3)", "rgb"), None);
    assert_eq!(arguments("rgb(1,2,3", "rgb"), None);
    assert_eq!(arguments("rg", "rgb"), None);
    assert_eq!(arguments("hsl(1,2,3)", "rgb"), None);
    assert_eq!(arguments("ŕgb(1)", "rgb"), None);
}

#[test]
fn colours_are_named_as_ffmpeg_names_them_in_any_case() {
    assert_eq!(named("red"), Some(0xFF_00_00));
    assert_eq!(named("PeachPuff"), Some(0xFF_DA_B9));
    assert_eq!(named("YELLOWGREEN"), Some(0x9ACD32));
    assert_eq!(named("grey"), None);
    assert_eq!(named("rebeccapurple"), None);
    assert_eq!(named(""), None);
    assert!(
        NAMES
            .windows(2)
            .all(|pair| pair[0].0.to_ascii_lowercase() < pair[1].0.to_ascii_lowercase())
    );
}
