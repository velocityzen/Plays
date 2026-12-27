use ffmpeg::Rational;

use super::*;

/// Milliseconds, from the start.
const AT: Timeline = Timeline {
    time_base: 0.001,
    offset: 0.0,
};

/// A decoder of a track of format `id`, with no header.
pub(super) fn decoder_of(id: codec::Id) -> ffmpeg::decoder::Subtitle {
    let mut parameters = codec::Parameters::new();
    // SAFETY: the parameters are this test's own.
    unsafe {
        let raw = parameters.as_mut_ptr();
        (*raw).codec_type = ffmpeg::ffi::AVMediaType::AVMEDIA_TYPE_SUBTITLE;
        (*raw).codec_id = id.into();
    }
    ffmpeg_safe::subtitle_decoder(&parameters, Rational(1, 1000), None, None).unwrap()
}

/// A packet of `text` at `pts`, showing for `duration`, 0 if it doesn't
/// say.
pub(super) fn packet(text: &[u8], pts: Option<i64>, duration: i64) -> Packet {
    let mut packet = Packet::copy(text);
    packet.set_pts(pts);
    packet.set_duration(duration);
    packet
}

/// The words `shown` has, a line for each of its texts.
fn words(shown: &Shown) -> Vec<&str> {
    shown.texts.iter().map(|text| text.text.as_str()).collect()
}

#[test]
fn a_line_shows_from_its_packets_time_for_as_long_as_it_says() {
    let mut decoder = decoder_of(codec::Id::SUBRIP);
    let mut words_of = Words::of_track(codec::Id::SUBRIP, &decoder, None, None);
    let line = packet(b"Hello", Some(1500), 1000);
    let shown = words_of.read(&mut decoder, &line, AT).unwrap();
    assert_eq!((shown.start, shown.end), (1.5, End::At(2.5)));
    assert_eq!(words(&shown), ["Hello"]);
    // On media whose timeline starts a second into its timestamps.
    let later = Timeline { offset: 1.0, ..AT };
    let shown = words_of.read(&mut decoder, &line, later).unwrap();
    assert_eq!((shown.start, shown.end), (0.5, End::At(1.5)));
}

#[test]
fn a_line_of_no_length_shows_only_where_its_file_doesnt_give_lengths() {
    let mut decoder = decoder_of(codec::Id::SUBRIP);
    let line = packet(b"Hello", Some(1500), 0);
    let mut unsaid = Words::of_track(codec::Id::SUBRIP, &decoder, None, None);
    let shown = unsaid.read(&mut decoder, &line, AT).unwrap();
    assert_eq!((shown.start, shown.end), (1.5, End::Unknown));
    let mut given = unsaid.with_durations(true);
    assert!(given.read(&mut decoder, &line, AT).is_none());
}

#[test]
fn a_packet_of_no_time_shows_nothing() {
    for id in [codec::Id::SUBRIP, codec::Id::SAMI] {
        let mut decoder = decoder_of(id);
        let mut words_of = Words::of_track(id, &decoder, None, None);
        let line = packet(b"<P>Hello", None, 1000);
        assert!(words_of.read(&mut decoder, &line, AT).is_none(), "{id:?}");
    }
}

#[test]
fn a_sami_files_class_shows_till_its_next_sync_whatever_the_others_say() {
    let mut decoder = decoder_of(codec::Id::SAMI);
    let of = |class: Option<&str>| {
        Words::of_track(codec::Id::SAMI, &decoder_of(codec::Id::SAMI), None, None)
            .with_class(class.map(str::to_owned))
    };
    let sync = b"<SYNC Start=1000><P Class=ENCC>Hello<P Class=FRCC>Bonjour";
    let clears = b"<SYNC Start=2000><P Class=ENCC>&nbsp;";
    let mut english = of(Some("ENCC"));
    let shown = english.read(&mut decoder, &packet(sync, Some(1000), 0), AT);
    let shown = shown.unwrap();
    assert_eq!((shown.start, shown.end), (1.0, End::Next));
    assert_eq!(words(&shown), ["Hello"]);
    let shown = english.read(&mut decoder, &packet(clears, Some(2000), 0), AT);
    assert!(shown.unwrap().texts.is_empty(), "cleared");
    let mut french = of(Some("FRCC"));
    let shown = french.read(&mut decoder, &packet(sync, Some(1000), 0), AT);
    assert_eq!(words(&shown.unwrap()), ["Bonjour"]);
    let shown = french.read(&mut decoder, &packet(clears, Some(2000), 0), AT);
    assert!(shown.is_none(), "nothing of its own");
}
