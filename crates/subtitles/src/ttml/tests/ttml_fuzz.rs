use hegel::TestCase;

use super::*;
use crate::cue::properties::assert_covered;
use crate::testing::{broken_bytes, broken_text};

/// A document of what TTML has: styles, regions, times as clocks, frames
/// and ticks, runs in runs, and characters by name and number.
const WHOLE: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<!-- a comment -->
<tt xmlns="http://www.w3.org/ns/ttml" xmlns:tts="http://www.w3.org/ns/ttml#styling"
 xmlns:ttp="http://www.w3.org/ns/ttml#parameter" xml:lang="en" ttp:frameRate="25"
 ttp:frameRateMultiplier="1000 1001" ttp:tickRate="1000" ttp:cellResolution="40 20">
<head><styling>
<style xml:id="a" tts:color="#ff000080" tts:fontFamily="Arial, serif" tts:fontSize="1.5c 1c"/>
<style xml:id="b" style="a" tts:backgroundColor="rgba(0,0,0,128)" tts:fontWeight="bold"/>
</styling><layout>
<region xml:id="r" tts:origin="10% 80%" tts:extent="80% 10%" tts:displayAlign="after">
<style tts:textAlign="center"/></region>
</layout></head>
<body style="b"><div begin="1s">
<p region="r" begin="00:00:01.500" end="00:00:04:12">One<br/>two &amp; <span
 tts:fontStyle="italic" begin="0.5s" dur="1s">three</span></p>
<p xml:id="p" begin="5000t" dur="25f" xml:space="preserve">  Four&#65;&#x1F600; </p>
<p begin="2s"><set tts:color="blue" begin="1s"/><![CDATA[<five>]]></p>
</div></body></tt>"##;

/// A broken document, in UTF-8 or UTF-16, its letters broken or its bytes,
/// is read or refused: whole text in time order, one after another,
/// each for a while.
#[hegel::test]
fn a_broken_document_reads_as_whole_cues_or_not_at_all(tc: TestCase) {
    let text = broken_text(&tc, WHOLE);
    let bytes = match tc.draw(hegel::generators::integers::<u8>().max_value(9)) {
        0 => {
            let units = text.encode_utf16().flat_map(u16::to_le_bytes);
            [0xFF, 0xFE].into_iter().chain(units).collect()
        }
        1 => broken_bytes(&tc, text.as_bytes()),
        _ => text.into_bytes(),
    };
    let Some(document) = Document::read(&bytes) else {
        return;
    };
    let mut last = f64::NEG_INFINITY;
    for cue in &document.cues {
        assert!(cue.start >= last, "{cue:?}");
        assert!(cue.end.is_none_or(|end| cue.start < end), "{cue:?}");
        last = cue.end.unwrap_or(f64::INFINITY);
        assert!(!cue.texts.is_empty());
        cue.texts.iter().for_each(assert_covered);
    }
}
