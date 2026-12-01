use std::path::{Path, PathBuf};

use ffmpeg_next::format::context::Input;
use ffmpeg_next::{Error, Packet, Rational, codec, frame, media};

use super::BitstreamFilter;
use crate::{init, input_file};

/// A fixture of the workspace's.
fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

/// `clip.mp4`, H.264 of square pixels, and its video's index.
fn clip() -> (Input, usize) {
    init().unwrap();
    let input = input_file(&fixture("clip.mp4")).unwrap();
    let index = input.streams().best(media::Type::Video).unwrap().index();
    (input, index)
}

/// `h264_metadata` saying the pixels are `shape`, for `input`'s `index`.
fn saying(input: &Input, index: usize, shape: &std::ffi::CStr) -> Result<BitstreamFilter, Error> {
    let stream = input.stream(index).unwrap();
    BitstreamFilter::new(
        c"h264_metadata",
        &[(c"sample_aspect_ratio", shape)],
        &stream.parameters(),
        stream.time_base(),
    )
}

/// The shape of the first picture decoded from `input`'s `index`, of
/// `parameters`, each packet rewritten by `filter` first.
fn first_shape(
    input: &mut Input,
    index: usize,
    parameters: codec::Parameters,
    mut filter: Option<&mut BitstreamFilter>,
) -> Rational {
    let mut decoder = codec::context::Context::from_parameters(parameters)
        .unwrap()
        .decoder()
        .video()
        .unwrap();
    let mut decoded = frame::Video::empty();
    for (stream, mut packet) in input.packets() {
        if stream.index() != index {
            continue;
        }
        if let Some(filter) = filter.as_deref_mut() {
            filter.rewrite(&mut packet).unwrap();
        }
        decoder.send_packet(&packet).unwrap();
        if decoder.receive_frame(&mut decoded).is_ok() {
            return decoded.aspect_ratio();
        }
    }
    decoder.send_eof().unwrap();
    decoder.receive_frame(&mut decoded).unwrap();
    decoded.aspect_ratio()
}

#[test]
fn rewrites_each_packet_and_the_header() {
    let (mut input, index) = clip();
    let parameters = input.stream(index).unwrap().parameters();
    assert_eq!(
        first_shape(&mut input, index, parameters, None),
        Rational::new(1, 1)
    );

    let (mut input, index) = clip();
    let mut filter = saying(&input, index, c"4/3").unwrap();
    let parameters = filter.parameters().unwrap();
    assert_eq!(
        first_shape(&mut input, index, parameters, Some(&mut filter)),
        Rational::new(4, 3)
    );
}

#[test]
fn leaves_a_packet_it_cant_rewrite_as_it_was() {
    let (mut input, index) = clip();
    let mut filter = saying(&input, index, c"4/3").unwrap();
    let mut garbled = Packet::copy(&[0xff; 16]);
    garbled.set_pts(Some(7));
    assert!(filter.rewrite(&mut garbled).is_err());
    assert_eq!(garbled.data(), Some(&[0xff; 16][..]));
    assert_eq!(garbled.pts(), Some(7));
    // And rewrites the next.
    let (_, mut packet) = input
        .packets()
        .find(|(stream, _)| stream.index() == index)
        .unwrap();
    let pts = packet.pts();
    filter.rewrite(&mut packet).unwrap();
    assert_eq!(packet.pts(), pts);
    assert!(packet.data().is_some_and(|data| !data.is_empty()));
}

#[test]
fn makes_no_filter_it_hasnt_or_cant_set() {
    let (input, index) = clip();
    let stream = input.stream(index).unwrap();
    let (parameters, time_base) = (stream.parameters(), stream.time_base());
    assert!(matches!(
        BitstreamFilter::new(c"no_such_filter", &[], &parameters, time_base),
        Err(Error::BsfNotFound)
    ));
    assert!(matches!(
        BitstreamFilter::new(
            c"h264_metadata",
            &[(c"no_such_option", c"1")],
            &parameters,
            time_base
        ),
        Err(Error::OptionNotFound)
    ));
    // Nor one for another codec.
    let sound = input.streams().best(media::Type::Audio).unwrap();
    assert!(
        BitstreamFilter::new(
            c"h264_metadata",
            &[],
            &sound.parameters(),
            sound.time_base()
        )
        .is_err()
    );
}
