use hegel::TestCase;
use hegel::generators::{self as gs, Generator};

use super::*;

/// The lines of master and media playlists, with every tag read.
const LINES: &[&str] = &[
    "#EXT-X-VERSION:8",
    "#EXT-X-INDEPENDENT-SEGMENTS",
    "#EXT-X-DEFINE:NAME=\"host\",VALUE=\"http://b.example\"",
    "#EXT-X-DEFINE:QUERYPARAM=\"token\"",
    "#EXT-X-DEFINE:IMPORT=\"host\"",
    "#EXT-X-START:TIME-OFFSET=-12.5,PRECISE=YES",
    "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"En, 5.1\",LANGUAGE=\"en\",DEFAULT=YES,URI=\"en.m3u8\"",
    "#EXT-X-MEDIA:TYPE=CLOSED-CAPTIONS,GROUP-ID=\"cc\",NAME=\"CC\",INSTREAM-ID=\"CC1\"",
    "#EXT-X-STREAM-INF:BANDWIDTH=1280000,CODECS=\"avc1.4d401e,mp4a.40.2\",RESOLUTION=640x360,FRAME-RATE=29.970,AUDIO=\"a\"",
    "#EXT-X-I-FRAME-STREAM-INF:BANDWIDTH=86000,URI=\"i.m3u8\"",
    "{$host}/low/{$token}.m3u8",
    "#EXT-X-TARGETDURATION:6",
    "#EXT-X-MEDIA-SEQUENCE:18446744073709551615",
    "#EXT-X-DISCONTINUITY-SEQUENCE:3",
    "#EXT-X-PLAYLIST-TYPE:VOD",
    "#EXT-X-MAP:URI=\"init.mp4\",BYTERANGE=\"720@0\"",
    "#EXT-X-KEY:METHOD=AES-128,URI=\"{$host}/key\",IV=0x000102030405060708090A0B0C0D0E0F",
    "#EXT-X-KEY:METHOD=NONE",
    "#EXT-X-PROGRAM-DATE-TIME:2026-01-02T03:04:05.678Z",
    "#EXT-X-DISCONTINUITY",
    "#EXTINF:5.96,A title, of two",
    "#EXT-X-BYTERANGE:18446744073709551615@7",
    "#EXT-X-BYTERANGE:100",
    "one.ts",
    "/two.ts?a=1#x",
    "#EXT-X-GAP",
    "#EXT-X-PART:DURATION=0.5,URI=\"p.mp4\"",
    "# a comment",
    "",
    "#EXT-X-ENDLIST",
];

/// A playlist of any of those lines, letters in some of them left out,
/// changed or put in.
#[hegel::composite]
fn playlist(tc: &TestCase) -> String {
    let up_to = |most: usize| tc.draw(gs::integers::<usize>().max_value(most));
    let mut text = String::from("#EXTM3U\n");
    for _ in 0..up_to(16) {
        let mut line: Vec<char> = tc.draw(gs::sampled_from(LINES)).chars().collect();
        if tc.draw(gs::weighted_booleans(0.3)) {
            let at = up_to(line.len());
            let some = at..at + up_to(line.len() - at);
            let more = tc.draw(hegel::one_of!(
                gs::text().max_size(4),
                gs::sampled_from(vec![
                    "=", ",", "\"", "{$", "}", "@", "-", "9e999", "nan", "0"
                ])
                .map(str::to_owned),
            ));
            line.splice(some, more.chars());
        }
        text.extend(line);
        text.push_str(tc.draw(gs::sampled_from(vec!["\n", "\r\n"])));
    }
    text
}

/// A broken master playlist is read or refused, and so is a media playlist
/// that takes its variables: its segments one after another, from its
/// start on, each a while long.
#[hegel::test]
fn broken_playlists_are_read_or_refused(tc: TestCase) {
    let url = Url::parse("http://a.example/x/list.m3u8?token=t").unwrap();
    let text = tc.draw(playlist());
    let master = Master::parse(&text, &url).ok();
    if let Some(master) = &master {
        assert!(master.variants.is_empty() || is_master(&text));
        for rendition in &master.renditions {
            let _ = (rendition.kind(), rendition.group());
        }
    }
    let imported = master.as_ref().map(|master| &master.variables);
    let Ok(mut list) = MediaPlaylist::parse(&tc.draw(playlist()), &url, imported) else {
        return;
    };
    assert!(list.duration().is_finite() && list.duration() >= 0.0);
    let start = list.default_start();
    assert!(start <= list.segments.len());
    let at = tc.draw(gs::sampled_from(vec![-1.0, 0.0, 3.0, 1e300, f64::NAN]));
    assert!(list.index_at(at) <= list.segments.len());
    let _ = list.reload_after();
    if let Some(asked) = list.requested_start(master.as_ref().and_then(|master| master.start)) {
        let starts = |segment: &Segment| segment.start == asked;
        let precise = list.ended && asked < list.duration();
        assert!(precise || list.segments.iter().any(starts), "at {asked}");
        assert!(
            list.ended || asked <= list.segments[start].start,
            "no nearer its end"
        );
    }
    for at in 0..list.segments.len() {
        let sequence = list.sequence_of(at);
        assert!(list.index_of(sequence) <= list.segments.len());
        assert!(list.matching_index(&list, at) <= list.segments.len());
    }
    if let Ok(next) = MediaPlaylist::parse(&tc.draw(playlist()), &url, imported) {
        list.align_to(&next);
        let _ = list.reaches(next.sequence);
    }
}
