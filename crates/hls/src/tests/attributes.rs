use super::*;

#[test]
fn a_quoted_value_keeps_its_commas_and_an_unquoted_one_ends_at_one() {
    let attributes = Attributes::parse("A=1,B=\"x,y=z\",C=two, D=\"open");
    let read: Vec<_> = ["A", "B", "C", "D"].map(|name| attributes.get(name)).into();
    assert_eq!(read, [Some("1"), Some("x,y=z"), Some("two"), Some("open")]);
    assert_eq!(attributes.written("B"), Some("\"x,y=z\""), "as written");
    assert_eq!(attributes.get("E"), None);
}

#[test]
fn written_again_they_read_as_they_were() {
    let list = "BANDWIDTH=1280000,CODECS=\"avc1.4d401f,mp4a.40.2\",RESOLUTION=1280x720";
    let attributes = Attributes::parse(list);
    assert_eq!(attributes.to_string(), list);
    let names: Vec<&str> = attributes.iter().map(|(name, _)| name).collect();
    assert_eq!(names, ["BANDWIDTH", "CODECS", "RESOLUTION"]);
}

#[test]
fn a_quoted_value_set_takes_its_place_or_comes_last() {
    let mut attributes = Attributes::parse("METHOD=AES-128,URI=\"k\",IV=0x1");
    attributes.set_quoted("URI", "http://example.com/k");
    attributes.set_quoted("KEYFORMAT", "identity");
    assert_eq!(
        attributes.to_string(),
        "METHOD=AES-128,URI=\"http://example.com/k\",IV=0x1,KEYFORMAT=\"identity\""
    );
}

#[test]
fn what_is_not_a_list_has_no_attributes() {
    for list in ["", "NONE", ","] {
        assert_eq!(Attributes::parse(list), Attributes::default(), "{list:?}");
    }
}
