use super::*;

fn canvas(width: usize, height: usize, pixel: impl Fn(usize, usize) -> [u16; 3]) -> Canvas {
    Canvas {
        width,
        height,
        pixels: (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .map(|(x, y)| pixel(x, y))
            .collect(),
        hdr: None,
    }
}

#[test]
fn names_files_by_media_and_position() {
    assert_eq!(file_name("movie.mkv", 5025.678), "movie 01-23-45.678");
    assert_eq!(file_name("a.b.mp4", 0.0), "a.b 00-00-00.000");
    assert_eq!(file_name("clip", 59.9996), "clip 00-01-00.000");
    assert_eq!(file_name("live?id=3", 1.5), "live-id=3 00-00-01.500");
    assert_eq!(file_name("", 1.0), "Plays 00-00-01.000");
}

#[test]
fn saves_without_replacing() {
    let folder = crate::files::test_folder("shots");
    let first = save(&folder, "clip 00-00-01.000", "png", b"one").unwrap();
    let second = save(&folder, "clip 00-00-01.000", "png", b"two").unwrap();
    assert_eq!(first.file_name().unwrap(), "clip 00-00-01.000.png");
    assert_eq!(second.file_name().unwrap(), "clip 00-00-01.000 2.png");
    assert_eq!(fs::read(&first).unwrap(), b"one");
    assert_eq!(fs::read(&second).unwrap(), b"two");
}

#[test]
fn frames_the_picture_as_it_shows() {
    // A 4 x 2 picture whose pixels say where they are.
    let picture = || canvas(4, 2, |x, y| [x as u16, y as u16, 0]);
    let at = |canvas: &Canvas, x: usize, y: usize| canvas.pixels[y * canvas.width + x];
    let framing = |turns, mirrored| {
        let adjustments = Adjustments {
            orientation: Orientation::new(turns, mirrored),
            ..Adjustments::default()
        };
        Framing::new((4, 2), Orientation::UPRIGHT, &adjustments).unwrap()
    };
    let plain = picture().framed(&framing(0, false));
    assert_eq!(plain.pixels, picture().pixels);
    // A quarter turn clockwise: the top left shows the bottom left.
    let turned = picture().framed(&framing(1, false));
    assert_eq!((turned.width, turned.height), (2, 4));
    assert_eq!(at(&turned, 0, 0), [0, 1, 0]);
    assert_eq!(at(&turned, 1, 0), [0, 0, 0]);
    assert_eq!(at(&turned, 0, 3), [3, 1, 0]);
    let mirrored = picture().framed(&framing(0, true));
    assert_eq!(at(&mirrored, 0, 0), [3, 0, 0]);
    assert_eq!(at(&mirrored, 3, 1), [0, 1, 0]);
    // Cropped square: the middle two columns.
    let square = Framing::new(
        (4, 2),
        Orientation::UPRIGHT,
        &Adjustments {
            crop: Some(crate::ui::framing::CROPS[0]),
            ..Adjustments::default()
        },
    )
    .unwrap();
    let cropped = picture().framed(&square);
    assert_eq!((cropped.width, cropped.height), (2, 2));
    assert_eq!(at(&cropped, 0, 0), [1, 0, 0]);
    assert_eq!(at(&cropped, 1, 1), [2, 1, 0]);
}

#[test]
fn subtitles_over_hdr_are_at_reference_white() {
    let mut picture = canvas(1, 1, |_, _| [0; 3]);
    picture.hdr = Some(Transfer::Pq);
    let white = picture.signal([1.0; 3]);
    picture.blend(0, 0, white, 1.0);
    let reference = (0.5806 * 65535.0) as i32;
    assert!(
        picture.pixels[0]
            .iter()
            .all(|&s| (i32::from(s) - reference).abs() < 100)
    );
}

#[test]
fn encodes_png_and_jpeg() {
    let picture = canvas(16, 8, |x, y| [x as u16 * 4000, y as u16 * 8000, 30000]);
    let read = |bytes: Vec<u8>| {
        let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
            .read_info()
            .unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut pixels).unwrap();
        (reader.info().clone(), pixels)
    };
    let (info, pixels) = read(picture.encode(&ScreenshotSettings::default()).unwrap());
    assert_eq!((info.width, info.height), (16, 8));
    assert_eq!(
        (info.color_type, info.bit_depth),
        (png::ColorType::Rgb, png::BitDepth::Eight)
    );
    assert!(info.srgb.is_some() && info.coding_independent_code_points.is_none());
    // The last pixel of the first row: x 15, y 0.
    let last = 15 * 3;
    assert_eq!(&pixels[last..last + 3], &[233, 0, 117]);

    let mut hdr = canvas(16, 8, |_, _| [40000; 3]);
    hdr.hdr = Some(Transfer::Hlg);
    let (info, pixels) = read(hdr.encode(&ScreenshotSettings::default()).unwrap());
    assert_eq!(info.bit_depth, png::BitDepth::Sixteen);
    let cicp = info.coding_independent_code_points.expect("a cICP chunk");
    assert_eq!(
        [
            cicp.color_primaries,
            cicp.transfer_function,
            cicp.matrix_coefficients
        ],
        [9, 18, 0]
    );
    assert!(cicp.is_video_full_range_image);
    assert_eq!(u16::from_be_bytes([pixels[0], pixels[1]]), 40000);

    let jpeg_settings = ScreenshotSettings {
        format: ScreenshotFormat::Jpeg,
        ..ScreenshotSettings::default()
    };
    let jpeg = picture.encode(&jpeg_settings).unwrap();
    let decoded = image::load_from_memory(&jpeg).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (16, 8));
}
