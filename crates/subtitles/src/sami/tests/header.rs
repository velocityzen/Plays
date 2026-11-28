use super::*;

#[test]
fn a_headers_classes_are_those_its_style_gives_a_language() {
    let header = "<SAMI><HEAD><TITLE>x</TITLE><STYLE TYPE=\"text/css\"><!--\n\
                  P { margin-left: 8pt; font-size: 20pt; }\n\
                  .KRCC { Name: Korean; lang: ko-KR; SAMIType: CC; }\n\
                  .ENCC {name:English;LANG:en-US}\n\
                  .NOLANG { Name: Nothing; }\n\
                  #Source { color: red; lang: en; }\n\
                  .Empty { lang: ; }\n\
                  --></STYLE></HEAD><BODY>.FAKE { lang: xx; }";
    assert_eq!(
        classes(header),
        [
            Class {
                name: "KRCC".into(),
                language: Some("ko-KR".into()),
                title: Some("Korean".into()),
            },
            Class {
                name: "ENCC".into(),
                language: Some("en-US".into()),
                title: Some("English".into()),
            },
        ]
    );
    assert_eq!(classes("<SAMI><HEAD></HEAD>"), []);
    assert_eq!(classes("<TITLE>.A { lang: fr }</TITLE>"), [], "no STYLE");
    assert_eq!(classes("<style>.A { lang: fr "), [], "unclosed");
    assert_eq!(
        classes("<style>.A{lang:fr}.B{lang:de;}</style>")
            .iter()
            .map(|class| class.name.as_str())
            .collect::<Vec<_>>(),
        ["A", "B"]
    );
    assert_eq!(classes("<style><!--\n.C{lang:it}")[0].name, "C");
}
