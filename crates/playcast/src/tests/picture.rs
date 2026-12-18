use ffmpeg_next::{Rational, codec, media};

use super::*;
use crate::testing::ignored;

/// A `width` x `height` frame of `format`, its samples all `value`.
fn frame(format: Pixel, width: u32, height: u32, value: u16) -> frame::Video {
    let mut frame = frame::Video::new(format, width, height);
    for index in 0..frame.planes() {
        let (data, _) = ffmpeg_safe::plane_mut(&mut frame, index).unwrap();
        if format == Pixel::YUV420P10LE {
            for sample in data.as_chunks_mut::<2>().0 {
                *sample = value.to_le_bytes();
            }
        } else {
            data.fill(value as u8);
        }
    }
    frame
}

/// A picture fits within 720p, its pixels square, no larger than it was
/// decoded.
#[test]
fn a_picture_fits_within_720p() {
    let square = Rational::new(1, 1);
    assert_eq!(fitted(3840, 2160, square), (1280, 720));
    assert_eq!(fitted(1280, 710, square), (1280, 710));
    assert_eq!(fitted(640, 360, square), (640, 360));
    // A tall one fits its height.
    assert_eq!(fitted(1080, 1920, square), (404, 720));
    // PAL's wide pixels, which fit as they are, made square.
    assert_eq!(fitted(720, 576, Rational::new(16, 11)), (1046, 576));
    // No shape said is square, and a mad one is held in.
    assert_eq!(fitted(720, 576, Rational::new(0, 1)), (720, 576));
    assert_eq!(fitted(100, 100, Rational::new(1000, 1)), (1280, 80));
    assert_eq!(fitted(1, 1, square), (2, 2));
}

/// SDR is converted to BGRA as it is: mid grey stays mid grey.
#[test]
fn sdr_is_converted_as_it_is() {
    let mut grey = frame(Pixel::YUV420P, 64, 36, 128);
    grey.set_color_range(color::Range::MPEG);
    let made = Pictures::default().make(&grey).unwrap();
    assert_eq!((made.width, made.height, made.light), (64, 36, Light::Sdr));
    assert_eq!(made.bgra.len(), 64 * 36 * 4);
    for pixel in made.bgra.as_chunks::<4>().0 {
        let [blue, green, red, alpha] = *pixel;
        assert!(
            [blue, green, red]
                .iter()
                .all(|&value| (125..=136).contains(&value)),
            "{pixel:?}"
        );
        assert_eq!(alpha, 255);
    }
}

/// HDR10 and HLG are fitted to SDR: PQ's mid grey is darker than SDR's
/// white, but not black.
#[test]
fn hdr_is_fitted_to_sdr() {
    for (transfer, light) in [
        (
            color::TransferCharacteristic::SMPTE2084,
            Light::Hdr(hdr::Transfer::Pq),
        ),
        (
            color::TransferCharacteristic::ARIB_STD_B67,
            Light::Hdr(hdr::Transfer::Hlg),
        ),
    ] {
        let mut grey = frame(Pixel::YUV420P10LE, 3840, 2160, 512);
        grey.set_color_transfer_characteristic(transfer);
        grey.set_color_space(color::Space::BT2020NCL);
        grey.set_color_range(color::Range::MPEG);
        let mut pictures = Pictures::default();
        let made = pictures.make(&grey).unwrap();
        assert_eq!((made.width, made.height, made.light), (1280, 720, light));
        let [blue, green, red, alpha] = *made.bgra.as_chunks::<4>().0.first().unwrap();
        assert!(blue > 20 && blue < 250 && blue.abs_diff(red) < 8 && green.abs_diff(red) < 8);
        assert_eq!(alpha, 255);
        // A frame that's alike is converted again, the same.
        assert_eq!(pictures.make(&grey).unwrap().bgra, made.bgra);
    }
}

/// A frame with nothing in it makes no picture.
#[test]
fn an_empty_frame_makes_none() {
    assert!(Pictures::default().make(&frame::Video::empty()).is_err());
}

/// The first picture of a file's video in `ignore/`.
fn first_picture(name: &str) -> Option<Made> {
    let path = ignored(name)?;
    ffmpeg_safe::init().unwrap();
    let mut input = ffmpeg_safe::input_file(&path).unwrap();
    let stream = input.streams().best(media::Type::Video).unwrap();
    let index = stream.index();
    let context = codec::Context::from_parameters(stream.parameters()).unwrap();
    let mut decoder = context.decoder().video().unwrap();
    let mut decoded = frame::Video::empty();
    for (stream, packet) in input.packets() {
        if stream.index() != index {
            continue;
        }
        decoder.send_packet(&packet).unwrap();
        if decoder.receive_frame(&mut decoded).is_ok() {
            return Some(Pictures::default().make(&decoded).unwrap());
        }
    }
    panic!("{name} has no picture");
}

/// Dolby Vision profile 5 is reshaped from IPT, as Plays shows it: not
/// the purple and green its samples are, read as YCbCr.
#[test]
fn dolby_vision_5_is_reshaped() {
    let Some(made) = first_picture("Mystery Box Dolby Vision Profile 5.mp4") else {
        return;
    };
    assert_eq!(
        (made.width, made.height, made.light),
        (1280, 720, Light::DolbyVision)
    );
    let (mut sums, count) = ([0u64; 3], made.bgra.len() as u64 / 4);
    for pixel in made.bgra.as_chunks::<4>().0 {
        for (sum, value) in sums.iter_mut().zip(pixel) {
            *sum += u64::from(*value);
        }
    }
    let [blue, green, red] = sums.map(|sum| sum / count);
    // Read as YCbCr, IPT is far greener than red or blue.
    assert!(green < red.max(blue) + 40, "{blue} {green} {red}");
}

/// Dolby Vision profile 8 shows as the HDR10 it carries.
#[test]
fn dolby_vision_8_shows_as_its_hdr10() {
    let Some(made) = first_picture("DV8_TEST.mp4") else {
        return;
    };
    assert_eq!(made.light, Light::Hdr(hdr::Transfer::Pq));
    // 3840x2014, a third of it, made even.
    assert_eq!((made.width, made.height), (1280, 670));
}
