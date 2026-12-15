use super::*;

fn ass(source: &str) -> String {
    let mut out = String::new();
    markup(source, &mut out);
    out
}

fn placed(source: &str, at: Coordinates) -> String {
    let mut out = String::new();
    to_ass(source, Some(at), &mut out);
    out
}

#[test]
fn tags_lines_and_spaces_are_as_ffmpeg_converts_them() {
    assert_eq!(
        ass("<i>Hello</i>\r\n<B>world</b>"),
        r"{\i1}Hello{\i0}\N{\b1}world{\b0}"
    );
    assert_eq!(ass("<u>a</u> <s>b</S>"), r"{\u1}a{\u0} {\s1}b{\s0}");
    // Set and cleared whatever they're in.
    assert_eq!(ass("<b>a<i>b</b>c</i>"), r"{\b1}a{\i1}b{\b0}c{\i0}");
    assert_eq!(
        ass("one<br>two<BR/>three<br />four"),
        r"one\Ntwo\Nthree\Nfour"
    );
    // Spaces at the start of a line and before its break, and breaks at
    // the end, are dropped; a blank line ends it.
    assert_eq!(ass("  a  \n  b \n\n"), r"a\Nb");
    assert_eq!(ass("a\n\nb"), "a");
    assert_eq!(ass("\na"), "");
    assert_eq!(ass("a<br>"), "a");
    assert_eq!(ass("a<br><br>"), "a");
    assert_eq!(ass("a  "), "a");
    // Tags it doesn't know are dropped; what isn't a tag is kept.
    assert_eq!(ass("<p>a</p><x_1/>"), "a");
    assert_eq!(ass("<>a</>"), "a");
    assert_eq!(ass("a <= b, c > d"), "a <= b, c > d");
    // Past spaces, as FFmpeg reads them.
    assert_eq!(ass("a < b > c"), r"a {\b1} c");
    assert_eq!(ass("a < p> b"), "a < p> b");
    assert_eq!(ass("1 <2> 3"), "1  3");
    assert_eq!(ass("<<guillemets>>"), "<<guillemets>>");
    assert_eq!(ass("<<b>>"), r"<{\b1}>");
    assert_eq!(ass("<i"), "<i");
    assert_eq!(ass("<a<b>"), r"<a{\b1}");
    assert_eq!(ass("<font color=red<b>x"), r"<font color=red{\b1}x");
    assert_eq!(ass("<</p>"), "<");
    let long = format!("<{}>", "a".repeat(128));
    assert_eq!(ass(&long), long);
    assert_eq!(ass(&format!("<{}>", "a".repeat(127))), "");
    // A tag before spaces keeps them.
    assert_eq!(ass("<i> a"), r"{\i1} a");
}

#[test]
fn fonts_nest_back_to_what_they_are_in() {
    assert_eq!(
        ass(r#"<font color="red" size=10>red <font size="50">big</font> red</font> none"#),
        r"{\c&HFF&}{\fs10}red {\fs50}big{\fs10} red{\fs}{\c} none"
    );
    assert_eq!(
        ass(r##"<font face="Times New Roman" color=#00ff00>a</font>"##),
        r"{\fnTimes New Roman}{\c&HFF00&}a{\c}{\fn}"
    );
    assert_eq!(
        ass("<font face=Arial>a<font face=Arial>b</font><font face=Serif>c</font></font>"),
        r"{\fnArial}a{\fnArial}b{\fnSerif}c{\fnArial}{\fn}"
    );
    assert_eq!(
        ass("<font color=blue>a<font color=blue>b</font>c</font>"),
        r"{\c&HFF0000&}a{\c&HFF0000&}bc{\c}"
    );
    assert_eq!(
        ass(r#"<FONT COLOR=red Size=2 face="A size=5">x</font>"#),
        r"{\c&HFF&}{\fs2}{\fnA size=5}x{\fs}{\c}{\fn}"
    );
    // A color, size or face it can't read is passed over.
    assert_eq!(ass("<font color=nope size=x>a</font>"), "a");
    // Closing what isn't open does nothing.
    assert_eq!(ass("a</font>b"), "ab");
    // Nested 15 deep at most.
    let deep = "<font size=1>".repeat(16) + &"</font>".repeat(16);
    assert_eq!(ass(&deep), r"{\fs1}".repeat(15) + r"{\fs}");
}

#[test]
fn override_blocks_are_kept_and_other_braces_show() {
    assert_eq!(ass(r"{\an8}{\i1}top{\i0}"), r"{\an8}{\i1}top{\i0}");
    assert_eq!(ass(r"{\an8\pos(1,2)}{\an2}x"), r"{\an8\pos(1,2)}{\an2}x");
    assert_eq!(ass("{sic} {"), r"\{sic} \{");
    assert_eq!(ass(r"{\i1 x"), r"\{\i1 x");
    // MicroDVD's styles and colors are read; its other tags dropped.
    assert_eq!(ass("{y:i,b}a\nb"), r"{\i1}{\b1}a{\b0}{\i0}\Nb");
    assert_eq!(ass("{y:i}a\nb\nc"), r"{\i1}a{\i0}\Nb\Nc");
    assert_eq!(ass("{Y:u}a\nb"), r"{\u1}a\Nb");
    assert_eq!(ass("{y:x}a"), "a");
    assert_eq!(
        ass("{c:$0000FF}a{C:$FF00}b{c:nope}"),
        r"{\c&HFF&}a{\c&HFF00&}b"
    );
    assert_eq!(ass("{c:$FF0000FF}a"), r"{\c&HFF&}a");
    assert_eq!(ass("{f:Arial}{s:20}{o:1,2}{P:0}{S:1}{F:x}a"), "a");
    assert_eq!(ass("{z:1}a"), r"\{z:1}a");
}

/// How many bytes `work` has braces look through for their close.
fn looked_at(work: impl FnOnce()) -> usize {
    LOOKED.with(|looked| looked.set(0));
    work();
    LOOKED.with(std::cell::Cell::get)
}

/// Braces are read in one go, however many none closes, or one far on
/// closes only the last of: the cue is looked through for a close once,
/// as far as its last brace at least, not again for each brace, which for
/// a million took minutes. What the last closes is read as it is.
#[test]
fn a_cue_of_braces_is_read_in_one_go() {
    let braces = "{".repeat(10_000);
    for (cue, shown) in [
        (braces.clone(), r"\{".repeat(10_000)),
        (format!("{braces}}}"), r"\{".repeat(10_000) + "}"),
        (format!("{braces}\\i1}}a"), r"\{".repeat(9_999) + r"{\i1}a"),
    ] {
        let mut read = String::new();
        let looked = looked_at(|| read = ass(&cue));
        assert!(read == shown, "{}", &read[..40]);
        assert!((braces.len()..=cue.len()).contains(&looked), "{looked}");
    }
    // Closes found far on are found again for braces after them, each
    // byte looked through once at most.
    let cue = r"{ {\b1}a{ {\i1}b{";
    let looked = looked_at(|| assert_eq!(ass(cue), r"\{ {\b1}a\{ {\i1}b\{"));
    assert!(looked <= cue.len(), "{looked}");
    assert_eq!(ass("{y:i}a{z}{c:$FF}b"), r"{\i1}a\{z}{\c&HFF&}b");
}

#[test]
fn entities_are_read() {
    assert_eq!(
        ass("&amp; &LT;&gt; &quot;&apos; &#65;&#x42;&#X43;"),
        r#"& <> "' ABC"#
    );
    assert_eq!(ass("a&nbsp;b&#160;c"), r"a\hb\hc");
    assert_eq!(ass("&#123;&#125;"), r"\{\}");
    // What isn't one is as it's written.
    assert_eq!(
        ass("a & b &unknown; &#0; &#x110000; &amp"),
        "a & b &unknown; &#0; &#x110000; &amp"
    );
    assert_eq!(ass("&verylongname;"), "&verylongname;");
    // Ten bytes long at most.
    assert_eq!(ass("&#x0001F600;&#x00001F600;"), "😀&#x00001F600;");
}

#[test]
fn a_number_with_a_sign_is_no_entity() {
    assert_eq!(ass("&#+65;&#x+41;&#-1;"), "&#+65;&#x+41;&#-1;");
    assert_eq!(ass("&#65;&#x41;"), "AA");
}

#[test]
fn coordinates_place_the_cue_on_ffmpegs_canvas() {
    // A box's middle, or where its text starts, from 720 × 480.
    assert_eq!(placed("a", [0, 0, 720, 480]), r"{\an5}{\pos(192,144)}a");
    assert_eq!(placed("a", [100, 50, 100, 50]), r"{\an1}{\pos(53,30)}a");
    assert_eq!(placed("a", [100, 50, 90, 60]), r"{\an1}{\pos(53,30)}a");
    assert_eq!(placed("a", [100, 50, 200, 40]), r"{\an1}{\pos(53,30)}a");
    assert_eq!(placed("a", [100, 50, -1, -1]), r"{\an1}{\pos(53,30)}a");
    assert_eq!(placed("a", [-1, 50, 100, 60]), "a");
    assert_eq!(placed("a", [10, -1, 100, 60]), "a");
    let mut out = String::new();
    to_ass("a", None, &mut out);
    assert_eq!(out, "a");
}
