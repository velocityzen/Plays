use super::*;

fn ass(source: &str, class: Option<&str>) -> Option<String> {
    let mut out = String::new();
    (Reader::default().to_ass(source, class, &mut out) == Synced::Shows).then_some(out)
}

fn synced(source: &str, class: Option<&str>) -> Synced {
    Reader::default().to_ass(source, class, &mut String::new())
}

#[test]
fn a_syncs_paragraphs_are_read_as_ffmpeg_reads_them() {
    let sync = "<SYNC Start=1000><P Class=KRCC>안녕\n  하세요<P class=\"ENCC\">Hello<br>\n  <i>there</i> &amp; you</SYNC>";
    // All of them, on lines of their own.
    assert_eq!(
        ass(sync, None).as_deref(),
        Some(r"안녕 하세요\NHello\N {\i1}there{\i0} & you")
    );
    // Or those of a class, in any case.
    assert_eq!(ass(sync, Some("krcc")).as_deref(), Some("안녕 하세요"));
    assert_eq!(
        ass(sync, Some("ENCC")).as_deref(),
        Some(r"Hello\N {\i1}there{\i0} & you")
    );
    // One without paragraphs of the class passes it by.
    assert_eq!(synced(sync, Some("FRCC")), Synced::Passes);
    assert_eq!(synced("<P subclass=A>y", Some("A")), Synced::Passes);
    assert_eq!(synced("", Some("A")), Synced::Shows);
    assert_eq!(synced("no paragraphs", None), Synced::Shows);
    // Who speaks first, in italics.
    let spoken = "<P Class=ENCC>Hi<P Class=ENCC ID=Source>Bob<P Class=KRCC ID=Source>밥";
    assert_eq!(
        ass(spoken, Some("ENCC")).as_deref(),
        Some(r"{\i1}Bob{\i0}\NHi")
    );
    // The last to say so.
    assert_eq!(
        ass("<P ID=Source>A<P ID=\"source\">B<P>x", None).as_deref(),
        Some(r"{\i1}B{\i0}\Nx")
    );
    // A paragraph that starts with a hard space clears what showed.
    assert_eq!(ass("<P Class=ENCC>  &nbsp;", None), None);
    let cleared = "<P Class=KRCC>&nbsp;<P Class=ENCC>Still";
    assert_eq!(ass(cleared, None), None);
    assert_eq!(ass(cleared, Some("ENCC")).as_deref(), Some("Still"));
    assert_eq!(ass("<P>a&nbsp;b", None).as_deref(), Some(r"a\hb"));
    // A break in any case, closed or not.
    assert_eq!(ass("<P>a<br", None).as_deref(), Some("a"));
    // Only `<P` before `>` or a space opens a paragraph.
    assert_eq!(ass("<PRE>x<P>y", None).as_deref(), Some("y"));
    assert_eq!(ass("<p\tclass=A>y", Some("A")).as_deref(), Some("y"));
    assert_eq!(ass("<P class=A", None).as_deref(), Some(""));
    assert_eq!(ass("<P>", None).as_deref(), Some(""));
    // A class's value up to a space, or its quote.
    assert_eq!(ass("<P CLASS = A ID=x>y", Some("A")).as_deref(), Some("y"));
}

#[test]
fn a_reader_reads_each_sync_afresh() {
    let mut reader = Reader::default();
    let mut out = String::new();
    let spoken = "<P ID=Source>Bob<P>Hi<P>there";
    assert_eq!(reader.to_ass(spoken, None, &mut out), Synced::Shows);
    assert_eq!(out, r"{\i1}Bob{\i0}\NHi\Nthere");
    out.clear();
    assert_eq!(reader.to_ass("<P>Bye", None, &mut out), Synced::Shows);
    assert_eq!(out, "Bye");
    out.clear();
    assert_eq!(reader.to_ass("<P>&nbsp;", None, &mut out), Synced::Clears);
    assert_eq!(reader.to_ass("<P>Again", None, &mut out), Synced::Shows);
    assert_eq!(out, "Again");
}
