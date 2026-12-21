use hegel::TestCase;
use hegel::generators as gs;

use super::tests::screen;
use super::*;

/// A side of a screen in pixels: any, often about the most an advert says.
fn side(tc: &TestCase) -> u32 {
    tc.draw(hegel::one_of!(
        gs::sampled_from(vec![0, 1, 65_535, 65_536, 65_537, u32::MAX]),
        gs::integers::<u32>(),
    ))
}

/// Whatever its screens' pixels, their HDR, and its sound's channels,
/// what it says it can do is read back whole from its advert, as another
/// Plays reads it.
#[hegel::test(test_cases = 300)]
fn what_it_says_is_read_back_whole_from_its_advert(tc: TestCase) {
    let decodes: BTreeSet<Codec> = Codec::ALL
        .into_iter()
        .filter(|_| tc.draw(gs::booleans()))
        .collect();
    let count = tc.draw(gs::integers::<usize>().max_value(4));
    let pixels: Vec<(u32, u32)> = (0..count).map(|_| (side(&tc), side(&tc))).collect();
    let hdr: Vec<bool> = (0..count).map(|_| tc.draw(gs::booleans())).collect();
    let screens: Vec<Screen> = (0..count).map(|n| screen(n as u32, 0., 0.)).collect();
    let channels = tc.draw(gs::optional(hegel::one_of!(
        gs::sampled_from(vec![0u16, 1, 64, 65, u16::MAX]),
        gs::integers::<u16>(),
    )));
    let said = of(
        &decodes,
        &screens,
        |s| pixels[s.id as usize],
        |s| hdr[s.id as usize],
        channels,
    );
    let txt = peers::advert("0123456789abcdef", "1.0", &said);
    let read = Capabilities::from_txt(|key| {
        txt.iter()
            .find(|(found, _)| found == key)
            .map(|(_, value)| value.as_str())
    });
    assert_eq!(read, said);
}
