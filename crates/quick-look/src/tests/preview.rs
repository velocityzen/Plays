use std::fs;

use enhancement::testing::{Layout, profile_7_media};
use media::output;
use media::testing::made::{made_from, media};
use media::testing::{fixture, test_folder, until};

use super::*;

/// The file at `path`, without a sound device, once it can show.
fn ready(path: &Path) -> Preview {
    let now = Instant::now();
    let mut preview = Preview::open(path, output::mixer(Time::System), now);
    until(|| {
        preview.tick();
        preview.is_ready(now)
    });
    preview
}

#[test]
fn a_video_waits_on_its_first_picture() {
    let preview = ready(&fixture("clip-chapters.mkv"));
    assert_eq!(preview.content(), Content::Video(160.0, 120.0));
    assert!(preview.shown().is_some());
    assert!(!preview.is_playing());
    assert_eq!(preview.position(), 0.0);
}

#[test]
fn a_turned_video_has_the_size_it_shows_in() {
    let clip = fixture("clip.mp4");
    let clip = clip.to_str().unwrap();
    let turned = ["-display_rotation", "90", "-i", clip, "-c", "copy"];
    let preview = ready(&media("turned.mkv", &turned));
    assert_eq!(preview.content(), Content::Video(120.0, 160.0));
}

#[test]
fn a_video_plays_and_pauses() {
    let mut preview = ready(&fixture("clip-chapters.mkv"));
    preview.play();
    assert!(preview.is_playing());
    preview.pause();
    assert!(!preview.is_playing());
}

#[test]
fn a_sound_has_its_title_and_artist() {
    let preview = ready(&fixture("tune.flac"));
    let Content::Sound(track) = preview.content() else {
        panic!("{:?}", preview.content());
    };
    assert_eq!(track.title, "Tone");
    assert_eq!(track.artist.as_deref(), Some("Plays"));
    assert_eq!(track.cover, None);
    assert!(preview.shown().is_none());
}

#[test]
fn a_sound_without_a_title_has_the_name_of_the_file() {
    let preview = ready(&fixture("tone.m4a"));
    let Content::Sound(track) = preview.content() else {
        panic!("{:?}", preview.content());
    };
    assert_eq!(track.title, "tone.m4a");
    assert_eq!(track.artist, None);
}

#[test]
fn a_damaged_file_says_why_without_its_folder() {
    let noise: Vec<u8> = (0..20_000_u32).map(|n| (n * n % 251) as u8).collect();
    let folder = test_folder("quick-look-damaged");
    fs::create_dir_all(&folder).unwrap();
    for (name, content) in [("noise.mkv", noise.as_slice()), ("empty.webm", &[])] {
        let path = folder.join(name);
        fs::write(&path, content).unwrap();
        let preview = ready(&path);
        let Content::Failed(reason) = preview.content() else {
            panic!("{:?}", preview.content());
        };
        let why = "Invalid data found when processing input";
        assert_eq!(reason, format!("could not open {name}: {why}"));
        assert!(preview.shown().is_none());
        assert_eq!(fs::read(&path).unwrap(), content, "the file is as it was");
    }
}

#[test]
fn a_file_that_is_gone_says_so() {
    let preview = ready(&test_folder("quick-look-gone").join("gone.mkv"));
    let gone = "could not open gone.mkv: No such file or directory";
    assert_eq!(preview.content(), Content::Failed(gone.into()));
}

const LINES: &str = "1\n00:00:00,000 --> 00:00:02,000\nHello\n";

/// A video with English and French sound, and with English and German
/// subtitles, none of which show by themselves.
fn with_tracks() -> Preview {
    let args = "-f lavfi -i testsrc=size=160x120:rate=25:duration=2 \
        -f lavfi -i sine=440:duration=2 -f lavfi -i sine=880:duration=2 -i lines.srt \
        -map 0 -map 1 -map 2 -map 3 -map 3 -c:v libx264 -c:a aac -c:s srt \
        -metadata:s:a:0 language=eng -metadata:s:a:1 language=fre \
        -metadata:s:s:0 language=eng -metadata:s:s:1 language=ger \
        -disposition:s 0";
    let args: Vec<_> = args.split_whitespace().collect();
    let files = [("lines.srt", LINES)];
    ready(&made_from("ffmpeg", "quick-look-tracks.mkv", &files, &args))
}

/// The title of the present choice in `menu`.
fn picked(preview: &Preview, menu: Menu) -> String {
    let items = preview.items(menu);
    let picked = items.into_iter().find(|item| item.is_picked);
    picked.expect("a choice").title
}

#[test]
fn the_menus_change_the_tracks_and_the_speed() {
    let mut preview = with_tracks();
    assert_eq!(preview.menus(), Menu::ALL);
    let now = |preview: &Preview| Menu::ALL.map(|menu| picked(preview, menu));
    assert_eq!(now(&preview), ["English", "Off", "1×"]);
    assert!(preview.subtitles().is_empty());

    let last = |preview: &Preview, menu| preview.items(menu).last().unwrap().pick;
    preview.pick(last(&preview, Menu::Audio));
    preview.pick(last(&preview, Menu::Subtitles));
    preview.pick(Pick::Speed(1.5));
    assert_eq!(now(&preview), ["French", "German", "1.5×"]);
    until(|| {
        preview.tick();
        !preview.subtitles().is_empty()
    });
    let text = &preview.subtitles()[0].texts[0].text;
    assert_eq!(&**text, "Hello");

    preview.pick(Pick::Subtitles(None));
    assert_eq!(picked(&preview, Menu::Subtitles), "Off");
    assert!(preview.subtitles().is_empty());
}

#[test]
fn a_file_with_one_sound_has_only_the_speed_to_choose() {
    let preview = ready(&fixture("clip-chapters.mkv"));
    assert_eq!(preview.menus(), [Menu::Speed]);
    let preview = ready(&test_folder("quick-look-gone").join("gone.mkv"));
    assert_eq!(preview.menus(), [], "it cannot play");
    assert_eq!(preview.items(Menu::Speed), []);
}

#[test]
fn the_badge_names_the_layers_of_dolby_vision() {
    let mut preview = ready(&profile_7_media(Layout::OneTrack));
    until(|| {
        preview.tick();
        preview.badge().as_deref() == Some("Dolby Vision 7 FEL")
    });
    // Its layer has a track of its own.
    let mut preview = ready(&profile_7_media(Layout::TwoTracks));
    until(|| {
        preview.tick();
        preview.badge().as_deref() == Some("Dolby Vision 7 FEL")
    });
}

#[test]
fn a_file_without_hdr_has_no_badge() {
    assert_eq!(ready(&fixture("clip-chapters.mkv")).badge(), None);
    assert_eq!(ready(&fixture("tune.flac")).badge(), None);
}

#[test]
fn quick_look_waits_two_seconds_at_most() {
    let opened = Instant::now();
    assert!(!waited_long(opened, opened));
    assert!(!waited_long(opened, opened + Duration::from_millis(1999)));
    assert!(waited_long(opened, opened + Duration::from_secs(2)));
}

#[test]
fn a_reason_is_one_line_without_the_folder() {
    let error = "could not open /a b/c  d.mkv: \n  Invalid data\nfound";
    assert_eq!(
        reason(error, "/a b/c  d.mkv", "c  d.mkv"),
        "could not open c  d.mkv: Invalid data found"
    );
    assert_eq!(reason("no decoder", "/x.mkv", "x.mkv"), "no decoder");
}

#[test]
fn the_times_leave_out_an_unknown_length() {
    assert_eq!(times(12.0, Some(225.0)), "0:12 / 3:45");
    assert_eq!(times(3725.0, Some(7200.0)), "1:02:05 / 2:00:00");
    assert_eq!(times(12.0, None), "0:12");
}
