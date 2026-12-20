use url::Url;

use super::*;

fn url() -> Url {
    Url::parse("http://example.com/live/list.m3u8?token=abc&cdn=b").unwrap()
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
        variables.replace("https://{$host}/{$q}/{$q}.ts").unwrap(),
        "https://cdn.example.com/720/720.ts"
    );
    assert!(
        matches!(variables.replace("a.ts").unwrap(), Cow::Borrowed("a.ts")),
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
        variables
            .replace("https://{$host}/a.ts?token={$token}")
            .unwrap(),
        "https://cdn.example.com/a.ts?token=abc"
    );
}

#[test]
fn what_is_not_a_reference_is_kept_as_written() {
    let variables = Variables::default();
    for line in ["{$}", "{$a b}", "{$open", "price {$", "{x}"] {
        assert_eq!(variables.replace(line).unwrap(), line, "{line:?}");
    }
}

#[test]
fn a_variable_used_or_imported_that_is_not_there_is_an_error() {
    let mut variables = Variables::default();
    assert_eq!(
        variables.replace("{$host}/a.ts"),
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
