use gpui::TestAppContext;

use super::super::audio::tests::playing;
use super::*;
use crate::api::{self, Invocation};
use crate::testing::fixture;

/// The size and the height of subtitles change in steps, each named with its
/// value. At the largest size, the note says that size again.
#[gpui::test]
fn names_the_size_and_the_height_it_sets(cx: &mut TestAppContext) {
    let (blocks, cx) = playing(vec![fixture("clip-subs.mkv")], cx);
    let run = |command: &str| {
        TestAppContext::update(&cx, |cx| api::run(Invocation::new(command), cx)).unwrap();
        cx.run_until_parked();
        let style = cx.read(|cx| cx.global::<Settings>().subtitles.clone());
        let note = blocks[0].read_with(&cx, |block, _| block.noted());
        (note.unwrap().to_string(), style)
    };
    let percent = |part: f32| (part * 100.0).round();

    let (note, style) = run("block.subtitles.up");
    assert_eq!(
        note,
        format!("Subtitle Height {}%", percent(style.position))
    );
    let (note, style) = run("block.subtitles.smaller");
    assert_eq!(note, format!("Subtitle Size {}%", percent(style.size)));

    let largest = *SUBTITLE_SIZE_RANGE.end();
    let last = std::iter::repeat_with(|| run("block.subtitles.bigger"))
        .take(100)
        .find(|(_, style)| style.size == largest)
        .map(|(note, _)| note);
    let said = format!("Subtitle Size {}%", percent(largest));
    assert_eq!(last.as_deref(), Some(&*said));
    assert_eq!(run("block.subtitles.bigger").0, said, "no larger");
}
