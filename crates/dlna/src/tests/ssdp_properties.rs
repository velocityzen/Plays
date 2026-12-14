use hegel::TestCase;
use hegel::generators::{self as gs, Generator};

use super::*;

/// A datagram an SSDP head might be: a start line and headers that
/// say anything, with the names SSDP reads among them.
#[hegel::composite]
fn datagram(tc: &TestCase) -> String {
    let start = hegel::one_of!(
        gs::sampled_from(vec![
            "NOTIFY * HTTP/1.1",
            "M-SEARCH * HTTP/1.1",
            "HTTP/1.1 200 OK",
            "HTTP/1.1 404 Not Found",
            "notify * HTTP/1.0",
        ])
        .map(str::to_owned),
        gs::text(),
    );
    let value = hegel::one_of!(
        gs::sampled_from(vec![
            "ssdp:alive",
            "ssdp:byebye",
            MEDIA_RENDERER,
            "uuid:a::urn:x",
            "::",
            "max-age=",
            "max-age=99999999999999999999999",
            "max-age=\"1800\", no-cache",
            "http://192.0.2.10/",
        ])
        .map(str::to_owned),
        gs::text(),
    );
    let name = hegel::one_of!(
        gs::sampled_from(vec!["NT", "NTS", "USN", "ST", "LOCATION", "CACHE-CONTROL"])
            .map(str::to_owned),
        gs::text(),
    );
    let mut datagram = tc.draw(start) + "\r\n";
    for (name, value) in tc.draw(gs::vecs(hegel::tuples!(name, value)).max_size(7)) {
        datagram.push_str(&format!("{name}: {value}\r\n"));
    }
    datagram + "\r\n"
}

#[hegel::test]
fn any_datagram_is_read_or_left_without_panicking(tc: TestCase) {
    let datagram = tc.draw(hegel::one_of!(
        datagram().map(String::into_bytes),
        gs::binary().max_size(511),
    ));
    if let Some(Message::Alive(advert)) = Message::parse(&datagram) {
        assert!(advert.max_age <= LONGEST_AGE);
    }
}

/// How long an advert says it lasts: as many seconds as it says, in
/// quotes or not; or a `max-age` that isn't a number; or none.
enum Said {
    Seconds(u64, bool),
    Bad(&'static str),
    Nothing,
}

#[hegel::test]
fn an_advert_lasts_as_long_as_it_says_up_to_a_day(tc: TestCase) {
    let said = match tc.draw(gs::integers::<u8>().max_value(4)) {
        0 => Said::Bad(tc.draw(gs::sampled_from(vec!["", "x", "-5", "1.5", "\"", "1 2"]))),
        1 => Said::Nothing,
        _ => Said::Seconds(
            tc.draw(hegel::one_of!(
                gs::integers::<u64>().max_value(3 * LONGEST_AGE.as_secs()),
                gs::integers::<u64>(),
            )),
            tc.draw(gs::booleans()),
        ),
    };
    let name = tc.draw(gs::sampled_from(vec!["max-age", "MAX-AGE", "Max-Age"]));
    let space = || gs::sampled_from(vec!["", " "]);
    // Among other directives, in any order: `s-maxage` is no `max-age`.
    let mut directives: Vec<String> = tc
        .draw(gs::subsequences(vec![
            "no-cache",
            "public",
            "s-maxage=5",
            "no-store",
        ]))
        .into_iter()
        .map(str::to_owned)
        .collect();
    let age = match &said {
        Said::Seconds(seconds, true) => Some(format!("\"{seconds}\"")),
        Said::Seconds(seconds, false) => Some(seconds.to_string()),
        Said::Bad(text) => Some((*text).to_owned()),
        Said::Nothing => None,
    };
    if let Some(age) = age {
        let at = tc.draw(gs::integers::<usize>().max_value(directives.len()));
        let (before, after) = (tc.draw(space()), tc.draw(space()));
        directives.insert(at, format!("{name}{before}={after}{age}"));
    }
    let control = match directives.is_empty() {
        true => String::new(),
        false => format!("CACHE-CONTROL: {}\r\n", directives.join(", ")),
    };
    // A device's NOTIFY, or its answer to a search.
    let datagram = if tc.draw(gs::booleans()) {
        format!(
            "NOTIFY * HTTP/1.1\r\n{control}NT: {MEDIA_RENDERER}\r\nNTS: ssdp:alive\r\n\
             USN: uuid:a::{MEDIA_RENDERER}\r\nLOCATION: http://192.0.2.10/\r\n\r\n"
        )
    } else {
        format!(
            "HTTP/1.1 200 OK\r\n{control}ST: {MEDIA_RENDERER}\r\n\
             USN: uuid:a::{MEDIA_RENDERER}\r\nLOCATION: http://192.0.2.10/\r\n\r\n"
        )
    };
    let Some(Message::Alive(advert)) = Message::parse(datagram.as_bytes()) else {
        panic!("an advert: {datagram}");
    };
    let lasts = match said {
        Said::Seconds(seconds, _) if seconds <= LONGEST_AGE.as_secs() => {
            Duration::from_secs(seconds)
        }
        Said::Seconds(..) => LONGEST_AGE,
        Said::Bad(_) | Said::Nothing => MAX_AGE,
    };
    assert_eq!(advert.max_age, lasts, "{datagram}");
}
