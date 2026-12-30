use super::*;

/// A picture `width` by `height`, all of one color, as gpui has it.
fn picture(width: u32, height: u32) -> Arc<RenderImage> {
    let pixels = image::RgbaImage::from_pixel(width, height, image::Rgba([10, 20, 200, 255]));
    Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]))
}

/// The size of the JPEG `bytes`, and its first pixel, as red, green and
/// blue.
fn jpeg(bytes: &[u8]) -> ((u32, u32), [u8; 3]) {
    let decoded = image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg)
        .expect("a JPEG")
        .to_rgb8();
    (decoded.dimensions(), decoded.get_pixel(0, 0).0)
}

#[test]
fn a_small_jpeg_or_png_cover_goes_to_a_speaker_as_the_file_holds_it() {
    for coded in [&b"\xff\xd8\xff\xe0small"[..], b"\x89PNG\r\n\x1a\nsmall"] {
        let found = Found {
            image: picture(2, 2),
            coded: Arc::from(coded),
        };
        assert_eq!(found.shown().for_speakers.as_deref(), Some(coded));
    }
}

#[test]
fn a_large_cover_or_another_kind_goes_to_a_speaker_as_a_jpeg_600_pixels_a_side() {
    let mut large = vec![0; MAX_SPEAKER + 1];
    large[..3].copy_from_slice(&[0xff, 0xd8, 0xff]);
    for (coded, (width, height), made) in [
        (large, (1200, 300), (600, 150)),
        (b"BMbitmap".to_vec(), (300, 1200), (150, 600)),
        (b"II*\0tiff".to_vec(), (40, 30), (40, 30)),
    ] {
        let found = Found {
            image: picture(width, height),
            coded: coded.into(),
        };
        let cover = found.shown().for_speakers.expect("made a JPEG");
        let (size, pixel) = jpeg(&cover);
        assert_eq!(size, made);
        // gpui's BGRA, as red, green and blue, near enough as a JPEG keeps
        // it.
        let near = |a: u8, b: u8| a.abs_diff(b) <= 8;
        assert!(
            near(pixel[0], 200) && near(pixel[1], 20) && near(pixel[2], 10),
            "{pixel:?}"
        );
    }
}

/// A cover a pixel wide and `height` high.
fn shown(height: u32) -> Shown {
    Shown {
        image: picture(1, height),
        for_speakers: Some(Arc::from([height as u8])),
    }
}

/// Whether `cover` is known, and how high the one that shows is.
fn known(cover: &Cover) -> (bool, Option<i32>) {
    let height = cover.shown().map(|shown| {
        let height = shown.image.size(0).height.0;
        // For a speaker, it's the same one.
        assert_eq!(shown.for_speakers.as_deref(), Some(&[height as u8][..]));
        height
    });
    (cover.is_known(), height)
}

#[test]
fn a_cover_found_after_one_shows_changes_neither_it_nor_its_bytes() {
    let mut cover = Cover::default();
    cover.found(Some(shown(1)));
    cover.found(Some(shown(2)));
    assert_eq!(known(&cover), (true, Some(1)));
}

/// A cover sent shows where the file has none, whichever is known first,
/// and which that is isn't known before both are.
#[test]
fn a_cover_sent_shows_where_the_file_has_none() {
    // Here before the file is looked through.
    let mut cover = Cover::default();
    cover.sent();
    cover.came(Some(shown(2)));
    assert_eq!(known(&cover), (false, None));
    cover.found(None);
    assert_eq!(known(&cover), (true, Some(2)));

    // Here after it.
    let mut cover = Cover::default();
    cover.sent();
    cover.found(None);
    assert_eq!(known(&cover), (false, None));
    cover.came(Some(shown(2)));
    assert_eq!(known(&cover), (true, Some(2)));

    // Sent once the file is known to have none.
    let mut cover = Cover::default();
    cover.found(None);
    assert_eq!(known(&cover), (true, None));
    cover.sent();
    assert_eq!(known(&cover), (false, None));
    cover.came(Some(shown(2)));
    assert_eq!(known(&cover), (true, Some(2)));
}

#[test]
fn the_files_own_cover_shows_whatever_is_sent() {
    let sent = |cover: &mut Cover| cover.came(Some(shown(2)));
    let own = |cover: &mut Cover| cover.found(Some(shown(3)));
    let expect = Cover::sent;
    type Step<'a> = &'a dyn Fn(&mut Cover);
    let orders: [[Step<'_>; 3]; 3] = [
        [&expect, &sent, &own],
        [&expect, &own, &sent],
        [&own, &expect, &sent],
    ];
    for (i, order) in orders.iter().enumerate() {
        let mut cover = Cover::default();
        for step in order {
            step(&mut cover);
        }
        assert_eq!(known(&cover), (true, Some(3)), "order {i}");
    }
}

/// One that can't be had is as none sent.
#[test]
fn a_cover_sent_that_never_comes_leaves_none_known() {
    let mut cover = Cover::default();
    cover.sent();
    cover.came(None);
    assert_eq!(known(&cover), (false, None));
    cover.found(None);
    assert_eq!(known(&cover), (true, None));

    let mut cover = Cover::default();
    cover.sent();
    cover.found(None);
    cover.came(None);
    assert_eq!(known(&cover), (true, None));
}

/// Another sent while the first is waited for: whichever is here first
/// shows, and the cover is known by then.
#[test]
fn a_second_cover_sent_while_one_is_waited_for_is_waited_for_too() {
    let mut cover = Cover::default();
    cover.sent();
    cover.found(None);
    cover.sent();
    assert_eq!(known(&cover), (false, None));
    cover.came(Some(shown(2)));
    assert_eq!(known(&cover), (true, Some(2)));
    cover.came(Some(shown(3)));
    assert_eq!(known(&cover), (true, Some(2)));
}

/// A cover not sent, or no more expected, changes nothing.
#[test]
fn a_cover_that_comes_with_none_expected_is_passed_over() {
    let mut cover = Cover::default();
    cover.came(Some(shown(2)));
    cover.found(None);
    assert_eq!(known(&cover), (true, None));
    cover.came(Some(shown(2)));
    assert_eq!(known(&cover), (true, None));
}

#[test]
fn a_cover_taken_is_gone_and_one_not_known_yet_shows_all_the_same() {
    let mut cover = Cover::default();
    assert!(cover.take().is_none());
    assert_eq!(known(&cover), (false, None), "looked for still");
    cover.found(Some(shown(2)));
    assert!(cover.take().is_some());
    assert_eq!(known(&cover), (true, None));
    assert!(cover.take().is_none());
}
