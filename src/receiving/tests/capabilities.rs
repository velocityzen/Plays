use gpui::{Bounds, point, px, size};
use hegel::generators as gs;

use super::*;

pub(super) fn screen(id: u32, across: f32, down: f32) -> Screen {
    Screen {
        id,
        name: format!("Screen {id}"),
        bounds: Bounds::new(point(px(0.), px(0.)), size(px(across), px(down))),
        built_in: false,
    }
}

/// A screen's pixels as its bounds have them, as off macOS.
fn bounded(screen: &Screen) -> (u32, u32) {
    let size = screen.bounds.size;
    (f32::from(size.width) as u32, f32::from(size.height) as u32)
}

#[test]
fn it_says_its_largest_screen_its_hdr_and_its_sounds_channels() {
    let decodes = BTreeSet::from([Codec::H264, Codec::Hevc]);
    let screens = [
        screen(1, 3008., 1692.),
        screen(2, 3840., 1600.),
        screen(3, 1920., 1080.),
    ];
    let said = of(&decodes, &screens, bounded, |s| s.id == 3, Some(6));
    assert_eq!(said.decodes, decodes);
    assert_eq!(said.screen, Some((3840, 1600)), "the most pixels");
    assert_eq!(
        said.hdr,
        BTreeSet::from(Hdr::ALL),
        "where any screen shows it"
    );
    assert_eq!(said.channels, Some(6));

    // Read back from its advert, as another Plays finds it.
    let txt = peers::advert("id", "1.0", &said);
    let read = Capabilities::from_txt(|key| {
        txt.iter()
            .find(|(found, _)| found == key)
            .map(|(_, value)| value.as_str())
    });
    assert_eq!(read, said);
}

#[test]
fn what_it_cant_tell_it_doesnt_say() {
    let said = of(&BTreeSet::new(), &[], bounded, |_| true, None);
    assert_eq!(said, Capabilities::default(), "no screens, no sound");
    let said = of(
        &BTreeSet::new(),
        &[screen(1, 0., 0.), screen(2, 1280., 0.)],
        bounded,
        |_| false,
        Some(0),
    );
    assert_eq!(said.screen, None, "a screen of no pixels");
    assert!(said.hdr.is_empty());
    assert_eq!(said.channels, None, "nor sound of no channels");
}

/// Each codec the system is asked of is one FFmpeg decodes, ProRes by
/// each of its kinds, but RAW, which no Plays decodes on its GPU.
#[test]
fn each_codec_is_asked_of_as_ffmpegs_own_and_prores_by_its_kind() {
    let mut asked = BTreeSet::new();
    for codec in Codec::ALL {
        let named = ffmpeg::decoder::find(id(codec)).map(|found| found.id());
        assert_eq!(named, Some(id(codec)), "{codec:?}");
        let kind = plays::prores(codec);
        assert_eq!(kind.is_some(), id(codec) == Id::PRORES, "{codec:?}");
        let what = format!("{:?} {kind:?}", id(codec));
        assert!(asked.insert(what), "{codec:?} asked of as another is");
    }
    let kinds: BTreeSet<_> = Codec::ALL.into_iter().filter_map(plays::prores).collect();
    let raw = decoders::ProRes::Raw;
    let all: BTreeSet<_> = (decoders::ProRes::ALL.into_iter())
        .filter(|&kind| kind != raw)
        .collect();
    assert_eq!(kinds, all);
}

/// Each kind of ProRes the system says the GPU decodes is in the advert,
/// and each it says it doesn't is left out, as are the other codecs.
#[hegel::test(test_cases = 200)]
fn each_kind_of_prores_the_system_says_it_decodes_is_said_and_no_other(tc: hegel::TestCase) {
    use decoders::ProRes;
    let kinds: BTreeSet<ProRes> = tc
        .draw(gs::vecs(gs::sampled_from(ProRes::ALL.to_vec())))
        .into_iter()
        .collect();
    let said = said_decoded(|_| false, |kind| kinds.contains(&kind));
    let said_kinds: BTreeSet<ProRes> = said.iter().filter_map(|&c| plays::prores(c)).collect();
    let decoded: BTreeSet<ProRes> = (kinds.iter().copied())
        .filter(|&kind| kind != ProRes::Raw)
        .collect();
    assert_eq!(said_kinds, decoded);
    assert!(said.iter().all(|&codec| plays::prores(codec).is_some()));
}

/// The codecs other than ProRes are said as the system says of each.
#[test]
fn each_other_codec_the_system_says_it_decodes_is_said() {
    let said = said_decoded(|id| id == Id::HEVC || id == Id::AV1, |_| false);
    assert_eq!(said, [Codec::Hevc, Codec::Av1].into());
    let none = said_decoded(|_| false, |_| false);
    assert!(none.is_empty());
}

#[hegel::test(test_cases = 200)]
fn the_screen_it_says_is_one_of_its_largest(tc: hegel::TestCase) {
    let sizes: Vec<(u16, u16)> =
        tc.draw(gs::vecs(gs::tuples2(gs::integers(), gs::integers())).max_size(6));
    let screens: Vec<Screen> = sizes
        .iter()
        .enumerate()
        .map(|(n, &(across, down))| screen(n as u32, f32::from(across), f32::from(down)))
        .collect();
    let hdr: Vec<bool> = tc.draw(
        gs::vecs(gs::booleans())
            .min_size(screens.len())
            .max_size(screens.len()),
    );
    let said = of(
        &BTreeSet::new(),
        &screens,
        bounded,
        |s| hdr[s.id as usize],
        None,
    );
    let area = |(across, down): (u32, u32)| u64::from(across) * u64::from(down);
    match said.screen {
        None => assert!(screens.iter().all(|s| area(bounded(s)) == 0)),
        Some(said) => {
            assert!(screens.iter().any(|s| bounded(s) == said));
            assert!(area(said) > 0);
            assert!(screens.iter().all(|s| area(bounded(s)) <= area(said)));
        }
    }
    assert_eq!(!said.hdr.is_empty(), hdr.iter().any(|&shows| shows));
}
