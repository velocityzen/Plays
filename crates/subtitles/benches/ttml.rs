//! A TTML file read whole, as a file beside the video is when it's
//! picked.

use divan::{AllocProfiler, Bencher, black_box};
use subtitles::ttml::Document;

#[global_allocator]
static ALLOC: AllocProfiler = AllocProfiler::system();

fn main() {
    divan::main();
}

/// A document of `count` paragraphs a second apart, in a region at the
/// bottom, a span of each styled.
fn document(count: usize) -> String {
    let mut document = String::from(
        "<?xml version='1.0' encoding='UTF-8'?>\n\
         <tt xmlns='http://www.w3.org/ns/ttml' xmlns:tts='http://www.w3.org/ns/ttml#styling' \
         xml:lang='en'><head><styling><style xml:id='em' tts:fontStyle='italic' \
         tts:color='yellow'/></styling><layout><region xml:id='bottom' tts:origin='10% 80%' \
         tts:extent='80% 15%' tts:displayAlign='after' tts:textAlign='center'/></layout></head>\
         <body region='bottom'><div>\n",
    );
    for second in 0..count {
        document.push_str(&format!(
            "<p begin='{second}s' end='{second}.9s'>Where are you going,<br/>\
             <span style='em'>so late</span> at night?</p>\n"
        ));
    }
    document.push_str("</div></body></tt>\n");
    document
}

#[divan::bench]
fn document_read(bencher: Bencher) {
    let document = document(100);
    bencher.bench_local(|| Document::read(black_box(document.as_bytes())));
}
