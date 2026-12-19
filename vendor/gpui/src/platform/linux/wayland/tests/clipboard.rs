use super::*;

#[test]
fn contents_are_read_as_upstream_reads_them() {
    assert_eq!(
        Contents::Text.item(b"one\r\ntwo".to_vec()),
        Some(ClipboardItem::new_string("one\ntwo".into()))
    );
    assert_eq!(Contents::Text.item(vec![0xff]), None);
    let bytes = vec![1, 2, 3];
    assert_eq!(
        Contents::Image(ImageFormat::Png).item(bytes.clone()),
        Some(ClipboardItem {
            entries: vec![ClipboardEntry::Image(Image {
                format: ImageFormat::Png,
                id: hash(&bytes),
                bytes,
            })],
        })
    );
}
