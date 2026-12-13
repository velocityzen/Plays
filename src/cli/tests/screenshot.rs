use std::fs;
use std::path::Path;

use crate::cli::Unanswered;
use crate::cli::tests::{Ran, command_line};
use crate::files::test_folder;
use crate::media::probe::tests::everything;
use crate::testing::ignored;

fn path(path: &Path) -> &str {
    path.to_str().unwrap()
}

/// `plays screenshot FILE ARGS…`, asking no Plays.
fn screenshot(file: &Path, args: &[&str]) -> Ran {
    let mut all = vec!["screenshot", path(file)];
    all.extend_from_slice(args);
    command_line(None, Unanswered::Fails, &all)
}

/// A folder of the test's own, there.
fn folder(name: &str) -> std::path::PathBuf {
    let folder = test_folder(name);
    fs::create_dir_all(&folder).unwrap();
    folder
}

#[test]
fn a_frame_is_saved_here_without_plays_named_for_where_it_is() {
    let file = everything();
    let folder = folder("cli-screenshot-named");
    let at = |at: &str| screenshot(&file, &["--at", at, "-o", path(&folder)]);

    let second = at("1");
    assert_eq!((second.status, second.err.as_str()), (0, ""), "{second:?}");
    let named = folder.join("everything 00-00-01.000.png");
    assert_eq!(second.out, format!("{}\n", named.display()));
    let picture = image::open(&named).unwrap();
    assert_eq!((picture.width(), picture.height()), (320, 240));

    let frame = at("25f");
    let again = folder.join("everything 00-00-01.000 2.png");
    assert_eq!(
        frame.out,
        format!("{}\n", again.display()),
        "never replacing one"
    );
    assert_eq!(
        fs::read(&named).unwrap(),
        fs::read(&again).unwrap(),
        "frame 25 of 25 a second is at 1 s"
    );

    let first = at("0:00.0");
    let start = folder.join("everything 00-00-00.000.png");
    assert_eq!(first.out, format!("{}\n", start.display()));
    assert_ne!(fs::read(&start).unwrap(), fs::read(&named).unwrap());
}

#[test]
fn a_file_named_is_written_in_its_format_replacing_one_there() {
    let file = everything();
    let jpeg = folder("cli-screenshot-file").join("frame.jpg");
    fs::write(&jpeg, b"old").unwrap();
    let ran = screenshot(&file, &["--json", "-o", path(&jpeg)]);
    assert_eq!((ran.status, ran.err.as_str()), (0, ""), "{ran:?}");
    assert_eq!(ran.json(), serde_json::json!({ "path": jpeg }));
    let bytes = fs::read(&jpeg).unwrap();
    assert_eq!(
        image::guess_format(&bytes).unwrap(),
        image::ImageFormat::Jpeg
    );
}

#[test]
fn what_cant_be_done_is_said() {
    let file = everything();
    let folder = folder("cli-screenshot-refused");
    let webp = folder.join("frame.webp");
    let jpeg = folder.join("frame.jpg");
    for (args, status, said) in [
        (
            vec!["-o", path(&webp)],
            2,
            "frame.webp: name a .png or .jpg file, or a folder",
        ),
        (
            vec!["--hdr", "-o", path(&jpeg)],
            2,
            "HDR is kept only in a PNG",
        ),
        (vec!["--at", "1:75"], 2, "a time, as 90, 90.5s, 1:30"),
        (vec!["--hdr", "--sdr"], 2, "cannot be used with"),
    ] {
        let ran = screenshot(&file, &args);
        assert_eq!(ran.status, status, "{args:?}: {ran:?}");
        assert!(ran.err.contains(said), "{args:?}: {}", ran.err);
        assert_eq!(ran.out, "");
    }
    assert!(!webp.exists() && !jpeg.exists());

    let missing = screenshot(Path::new("missing.mkv"), &["-o", path(&folder)]);
    assert_eq!(missing.status, 1, "{missing:?}");
    assert!(missing.err.starts_with("plays: "), "{}", missing.err);
    assert!(missing.err.contains("missing.mkv"), "{}", missing.err);
}

/// Dolby Vision's own curve and trims for its shot, or each of Plays'
/// curves, as asked, each its own picture: its own by default, as a block
/// has it at first.
#[test]
fn hdr_is_tone_mapped_by_the_videos_own_curves_or_each_of_plays_as_asked() {
    let Some(file) = ignored("Mystery Box Dolby Vision Profile 5.mp4") else {
        return;
    };
    let folder = folder("cli-screenshot-tone-mapping");
    let take = |name: &str, args: &[&str]| {
        let out = folder.join(format!("{name}.png"));
        let mut all = vec!["--at", "2"];
        all.extend_from_slice(args);
        all.extend_from_slice(&["-o", path(&out)]);
        let ran = screenshot(&file, &all);
        assert_eq!((ran.status, ran.err.as_str()), (0, ""), "{ran:?}");
        image::open(out).unwrap().to_rgb8()
    };
    let curves = [
        "auto",
        "bt2390",
        "dolby-static",
        "dolby-static-203",
        "reinhard",
    ];
    let taken: Vec<_> = curves
        .iter()
        .map(|curve| take(curve, &["--tone-mapping", curve]))
        .collect();
    for (at, picture) in taken.iter().enumerate() {
        for (other, by) in taken[at + 1..].iter().zip(&curves[at + 1..]) {
            assert!(picture != other, "{} and {by} alike", curves[at]);
        }
    }
    assert!(take("default", &[]) == taken[0], "not the video's own");
}

/// The credits on black of a Dolby Vision profile 7 sample, whose shots'
/// level 1 says they're no brighter than 0.008 nits, under the 100 nits
/// Dolby's tools give a shot's brightest at least: tone mapped by the
/// video's own curves as by BT.2390's, their text bright.
#[test]
fn credits_on_black_whose_shots_level_1_is_too_dim_show_as_by_bt2390() {
    let Some(file) = ignored("titles-on-black-dv-p7.mkv") else {
        return;
    };
    let folder = folder("cli-screenshot-credits-on-black");
    for at in ["0.5", "2"] {
        let take = |curve: &str| {
            let out = folder.join(format!("{curve}-{at}.png"));
            let args = [
                "--at",
                at,
                "--sdr",
                "--tone-mapping",
                curve,
                "-o",
                path(&out),
            ];
            let ran = screenshot(&file, &args);
            assert_eq!((ran.status, ran.err.as_str()), (0, ""), "{ran:?}");
            image::open(out).unwrap().to_luma8()
        };
        let (auto, bt2390) = (take("auto"), take("bt2390"));
        assert!(auto == bt2390, "at {at} s, not as by BT.2390");
        let brightest = auto.pixels().map(|pixel| pixel[0]).max().unwrap();
        assert!(brightest >= 250, "at {at} s, the brightest is {brightest}");
    }
}

#[test]
fn video_with_alpha_is_saved_with_it_in_a_png_and_over_black_in_a_jpeg() {
    let Some(file) = ignored("prores/prores4444_with_transparency.mov") else {
        return;
    };
    let folder = folder("cli-screenshot-alpha");
    let ran = screenshot(&file, &["-o", path(&folder)]);
    assert_eq!((ran.status, ran.err.as_str()), (0, ""), "{ran:?}");
    let png = image::open(ran.out.trim_end()).unwrap();
    assert!(png.color().has_alpha(), "{:?}", png.color());
    let png = png.to_rgba8();
    let alpha: Vec<u8> = png.pixels().map(|pixel| pixel[3]).collect();
    assert!(alpha.contains(&0) && alpha.contains(&255));

    let jpeg = folder.join("frame.jpg");
    let ran = screenshot(&file, &["-o", path(&jpeg)]);
    assert_eq!((ran.status, ran.err.as_str()), (0, ""), "{ran:?}");
    let jpeg = image::open(&jpeg).unwrap().to_rgb8();
    // Where it's clear, black; where it's opaque, as in the PNG.
    let clear = png.pixels().position(|pixel| pixel[3] == 0).unwrap();
    let opaque = png.pixels().position(|pixel| pixel[3] == 255).unwrap();
    let at = |at: usize| {
        jpeg.get_pixel(at as u32 % jpeg.width(), at as u32 / jpeg.width())
            .0
    };
    assert!(at(clear).iter().all(|&c| c < 8), "{:?}", at(clear));
    let near = at(opaque)
        .iter()
        .zip(&png.pixels().nth(opaque).unwrap().0)
        .all(|(&a, &b)| a.abs_diff(b) < 24);
    assert!(near, "{:?}", at(opaque));
}
