use super::*;

#[test]
fn a_subtitle_file_is_kept_by_the_name_its_url_ends_in_and_no_other_path() {
    let name = |url: &str| {
        kept_as(url)
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned()
    };
    assert_eq!(name("http://a/b/Film.en.srt?token=1#x"), "Film.en.srt");
    assert_eq!(name("http://a/..%2F..%2Fetc%2Fpasswd"), "2F..2Fetc2Fpasswd");
    assert_eq!(name("http://a/"), "subtitles.srt");
    assert_eq!(name("http://a/..."), "subtitles.srt");
    assert_eq!(name("http://a/ü.srt"), "srt");
    let kept = kept_as("http://a/../../x.srt");
    let folder = std::env::temp_dir().join("plays-received");
    assert!(kept.starts_with(&folder), "{}", kept.display());
    assert_eq!(kept.parent().unwrap().parent().unwrap(), folder);
    assert_ne!(
        kept_as("http://a/x.srt").parent(),
        kept_as("http://a/x.srt").parent()
    );
}
