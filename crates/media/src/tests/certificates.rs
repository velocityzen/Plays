use super::*;

const URL: &str = "https://127.0.0.1:9/one/media.mkv";

/// The certificates of `pairs` of a URL and a certificate.
fn certificates(pairs: &[(&str, &str)]) -> Certificates {
    let owned = |&(url, pem): &(&str, &str)| (url.to_owned(), pem.to_owned());
    pairs.iter().map(owned).collect()
}

/// Each URL has its own, a clone the same, and another set none of them.
#[test]
fn a_url_has_the_certificate_it_came_with() {
    let cover = "https://127.0.0.1:9/one/cover.png";
    let told = certificates(&[(URL, "media"), (cover, "cover")]);
    assert_eq!(told.of(URL), Some("media"));
    assert_eq!(told.clone().of(cover), Some("cover"));
    assert_eq!(certificates(&[(URL, "another")]).of(URL), Some("another"));
    assert_eq!(Certificates::default().of(URL), None);
}

/// Any other URL has none, though it's at the same server.
#[test]
fn another_url_has_no_certificate() {
    let told = certificates(&[(URL, "media")]);
    for url in [
        "https://127.0.0.1:9/one/media.mk",
        "https://127.0.0.1:9/one/media.mkv?a=b",
        "https://127.0.0.1:9/one/",
        "http://127.0.0.1:9/one/media.mkv",
        "",
    ] {
        assert_eq!(told.of(url), None, "{url}");
    }
}

/// Of two for one URL, the last counts.
#[test]
fn the_last_certificate_of_a_url_counts() {
    let told = certificates(&[(URL, "first"), (URL, "second")]);
    assert_eq!(told.of(URL), Some("second"));
}
