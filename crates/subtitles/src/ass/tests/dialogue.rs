use super::*;

#[test]
fn reads_dialogue_lines() {
    let line = Dialogue::parse("12,0,Sign,Actor,0,15,0,,Hello, world");
    assert_eq!(
        line,
        Dialogue {
            style: "Sign",
            margins: [None, Some(15.0), None],
            text: "Hello, world",
        }
    );
    let line = Dialogue::parse("Dialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,Hi, there");
    assert_eq!((line.style, line.text), ("Default", "Hi, there"));
    // Too few fields to be a line: all of it is its text.
    assert_eq!(Dialogue::parse("Just words").text, "Just words");
}
