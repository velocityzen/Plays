use url::Url;

use super::*;

fn url() -> Url {
    Url::parse("http://example.com/live/list.m3u8?token=abc&cdn=b").unwrap()
}

/// `line` with `variables` replaced, as a playlist's first line.
fn replace<'a>(variables: &Variables, line: &'a str) -> Result<Cow<'a, str>, Error> {
    variables.replace(line, &mut Replaced::default())
}

/// A variable `v` of `length` bytes.
fn of_length(length: usize) -> Variables {
    let mut variables = Variables::default();
    let list = format!("NAME=\"v\",VALUE=\"{}\"", "x".repeat(length));
    variables.define(&list, &url(), None).unwrap();
    variables
}

#[test]
fn a_variable_defined_replaces_each_reference_to_it() {
    let mut variables = Variables::default();
    variables
        .define("NAME=\"host\",VALUE=\"cdn.example.com\"", &url(), None)
        .unwrap();
    variables
        .define("NAME=\"q\",VALUE=\"720\"", &url(), None)
        .unwrap();
    assert_eq!(
        replace(&variables, "https://{$host}/{$q}/{$q}.ts").unwrap(),
        "https://cdn.example.com/720/720.ts"
    );
    assert!(
        matches!(replace(&variables, "a.ts").unwrap(), Cow::Borrowed("a.ts")),
        "a line with none is left as it is"
    );
}

#[test]
fn a_variable_is_imported_from_the_master_or_taken_from_the_address() {
    let mut master = Variables::default();
    master
        .define("NAME=\"host\",VALUE=\"cdn.example.com\"", &url(), None)
        .unwrap();
    let mut variables = Variables::default();
    variables
        .define("IMPORT=\"host\"", &url(), Some(&master))
        .unwrap();
    variables
        .define("QUERYPARAM=\"token\"", &url(), None)
        .unwrap();
    assert_eq!(
        replace(&variables, "https://{$host}/a.ts?token={$token}").unwrap(),
        "https://cdn.example.com/a.ts?token=abc"
    );
}

#[test]
fn what_is_not_a_reference_is_kept_as_written() {
    let variables = Variables::default();
    for line in ["{$}", "{$a b}", "{$open", "price {$", "{x}", "{$é}", "{${$"] {
        assert_eq!(replace(&variables, line).unwrap(), line, "{line:?}");
    }
}

#[test]
fn a_variable_used_or_imported_that_is_not_there_is_an_error() {
    let mut variables = Variables::default();
    assert_eq!(
        replace(&variables, "{$host}/a.ts"),
        Err(Error::Undefined("host".into()))
    );
    assert_eq!(
        variables.define("IMPORT=\"host\"", &url(), None),
        Err(Error::Undefined("host".into())),
        "no master"
    );
    assert_eq!(
        variables.define("IMPORT=\"host\"", &url(), Some(&Variables::default())),
        Err(Error::Undefined("host".into()))
    );
    assert_eq!(
        variables.define("QUERYPARAM=\"key\"", &url(), None),
        Err(Error::Undefined("key".into()))
    );
}

#[test]
fn a_variable_defined_wrongly_or_again_is_an_error() {
    let mut variables = Variables::default();
    variables
        .define("NAME=\"a\",VALUE=\"1\"", &url(), None)
        .unwrap();
    for list in [
        "NAME=\"a\",VALUE=\"2\"",
        "NAME=\"b\"",
        "NAME=\"b c\",VALUE=\"1\"",
        "NAME=\"\",VALUE=\"1\"",
        "VALUE=\"1\"",
        "",
    ] {
        assert_eq!(
            variables.define(list, &url(), None),
            Err(Error::BadDefine(list.into())),
            "{list:?}"
        );
    }
    assert_eq!(variables.get("a"), Some("1"), "kept as first defined");
}

#[test]
fn a_line_takes_as_much_from_variables_as_it_may_and_no_more() {
    let too_long = Err(Error::TooLong("v".into()));
    // In one reference, or in many.
    for (length, times) in [(LINE_MOST, 1), (LINE_MOST / 64, 64)] {
        let variables = of_length(length);
        let line = "{$v}".repeat(times);
        let replaced = replace(&variables, &line).unwrap();
        assert_eq!(replaced, "x".repeat(LINE_MOST), "{times} times");
        assert_eq!(replace(&variables, &format!("{line}{{$v}}")), too_long);
    }
    assert_eq!(replace(&of_length(LINE_MOST + 1), "{$v}"), too_long);
    // What's written in a line isn't counted, only what's put into it.
    let long = "y".repeat(2 * LINE_MOST);
    let line = format!("{long}{{$v}}");
    let replaced = replace(&of_length(1), &line).unwrap();
    assert_eq!(replaced.len(), long.len() + 1);
}

#[test]
fn a_playlist_takes_as_much_from_variables_as_it_may_and_no_more() {
    let variables = of_length(LINE_MOST);
    let mut so_far = Replaced::default();
    for at in 0..PLAYLIST_MOST / LINE_MOST {
        assert!(variables.replace("{$v}", &mut so_far).is_ok(), "line {at}");
        assert!(variables.replace("a.ts", &mut so_far).is_ok());
    }
    assert_eq!(
        variables.replace("{$v}", &mut so_far),
        Err(Error::TooLong("v".into()))
    );
}

/// Each is looked at once: were the rest of the line looked through for
/// each, this would take minutes.
#[test]
fn a_line_of_millions_of_references_left_open_is_kept_as_written() {
    let variables = of_length(1);
    for end in ["", "}"] {
        let line = "{$".repeat(4 << 20) + end;
        assert!(replace(&variables, &line).unwrap() == line);
    }
}
