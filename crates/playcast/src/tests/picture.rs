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

/// SDR of 10-bit samples is as bright as of 8-bit ones.
#[test]
fn sdr_deeper_than_8_bits_is_as_bright() {
    for (luma, chroma) in [(200, 128), (120, 90)] {
        let made = |format, scale: u16| {
            let mut frame = frame(format, 1280, 720, 0);
            for index in 0..frame.planes() {
                let value = if index == 0 { luma } else { chroma } * scale;
                let (data, _) = ffmpeg_safe::plane_mut(&mut frame, index).unwrap();
                match scale {
                    1 => data.fill(value as u8),
                    _ => data
                        .as_chunks_mut::<2>()
                        .0
                        .iter_mut()
                        .for_each(|sample| *sample = value.to_le_bytes()),
                }
            }
            frame.set_color_range(color::Range::MPEG);
            frame.set_color_space(color::Space::BT709);
            let made = Pictures::default().make(&frame).unwrap();
            assert_eq!(made.light, Light::Sdr);
            width_and_colors(&made).1
        };
        let (eight, ten) = (made(Pixel::YUV420P, 1), made(Pixel::YUV420P10LE, 4));
        // A step apart at most: 8-bit samples shown at their size take
        // FFmpeg's fast path, which on x86-64 (SSSE3) rounds some a step
        // down. 10-bit ones read wrong are many steps off.
        let near = eight.iter().zip(ten).all(|(a, b)| (a - b).abs() <= 1.0);
        assert!(near, "{luma}: {ten:?}, not {eight:?}");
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

/// A `width` x `height` HLG frame of `format`, its colors changing across
/// it: as a GPU (P010) or software (planar) decoder gives 10-bit samples.
fn across(format: Pixel, width: u32, height: u32) -> frame::Video {
    let shift = if format == Pixel::P010LE { 6 } else { 0 };
    // Luma, blue and red at `x` of `width`.
    let at = |x: usize, which: usize| {
        let share = (x * 600 / width as usize) as u16;
        [300 + share, 200 + share, 800 - share][which]
    };
    let mut frame = frame::Video::new(format, width, height);
    let planes = frame.planes();
    for index in 0..planes {
        let (data, stride) = ffmpeg_safe::plane_mut(&mut frame, index).unwrap();
        for row in data.chunks_mut(stride) {
            for (sample_at, sample) in row.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                let value = match (index, planes) {
                    (0, _) => at(sample_at, 0),
                    // P010's second plane has both, blue first.
                    (1, 2) => at(sample_at / 2 * 2, 1 + sample_at % 2),
                    (1, _) => at(sample_at * 2, 1),
                    _ => at(sample_at * 2, 2),
                };
                *sample = (value << shift).to_le_bytes();
            }
        }
    }
    frame.set_color_transfer_characteristic(color::TransferCharacteristic::ARIB_STD_B67);
    frame.set_color_space(color::Space::BT2020NCL);
    frame.set_color_range(color::Range::MPEG);
    frame
}

/// Its width, and its blue, green and red on average.
fn width_and_colors(made: &Made) -> (u32, [f64; 3]) {
    let pixels = made.bgra.as_chunks::<4>().0;
    let mut sums = [0.0; 3];
    for pixel in pixels {
        for (sum, sample) in sums.iter_mut().zip(pixel) {
            *sum += f64::from(*sample);
        }
    }
    (made.width, sums.map(|sum| sum / pixels.len() as f64))
}

/// HDR video small enough to show at its size has the colors it has scaled
/// down, whether a GPU or software decoder decoded it.
#[test]
fn hdr_at_its_size_keeps_its_colors() {
    for format in [Pixel::P010LE, Pixel::YUV420P10LE] {
        let made = |width, height| {
            let made = Pictures::default().make(&across(format, width, height));
            width_and_colors(&made.unwrap())
        };
        let (scaled, expected) = made(1920, 1080);
        assert_eq!(scaled, 1280);
        for (width, height) in [(1280, 720), (960, 540)] {
            let (kept, colors) = made(width, height);
            assert_eq!(kept, width);
            let near = colors
                .iter()
                .zip(expected)
                .all(|(a, b)| (a - b).abs() < 2.0);
            assert!(
                near,
                "{format:?} {width}x{height}: {colors:?}, not {expected:?}"
            );
        }
    }
}

/// HDR is fitted to SDR from the primaries it says it has: one red coded in
/// BT.2020's and in P3's shows the same, though its codes differ.
#[test]
fn hdr_is_fitted_from_its_own_primaries() {
    let mut pictures = Pictures::default();
    for (primaries, codes) in [
        (color::Primaries::BT2020, [406, 476, 550]),
        (color::Primaries::Unspecified, [406, 476, 550]),
        (color::Primaries::SMPTE432, [406, 476, 562]),
    ] {
        let mut red = frame(Pixel::YUV420P10LE, 64, 36, 0);
        for (index, code) in codes.into_iter().enumerate() {
            let (data, _) = ffmpeg_safe::plane_mut(&mut red, index).unwrap();
            for sample in data.as_chunks_mut::<2>().0 {
                *sample = u16::to_le_bytes(code);
            }
        }
        red.set_color_range(color::Range::MPEG);
        red.set_color_space(color::Space::BT2020NCL);
        red.set_color_primaries(primaries);
        red.set_color_transfer_characteristic(color::TransferCharacteristic::SMPTE2084);
        let (_, shown) = width_and_colors(&pictures.make(&red).unwrap());
        // In the order of its bytes: blue, green, red.
        let near = (shown.iter().zip([63.0, 88.0, 168.0])).all(|(a, b)| (a - b).abs() <= 2.0);
        assert!(near, "{primaries:?}: {shown:?}");
    }
}
