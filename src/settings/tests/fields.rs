#[cfg(unix)]
use std::os::unix::ffi::OsStrExt as _;
use std::path::PathBuf;

use serde_json::json;

use super::*;
use crate::settings::{
    AudioDevice, IconColor, Rgb, ScreenSpeakers, SeveralFiles, TimeDuration, TimePrecision,
    TimeShown, Visualizer,
};

/// The keys of the values in `value` at `at`, going into each object
/// that has something in it.
fn leaves(value: &Value, at: &str, keys: &mut Vec<String>) {
    match value {
        Value::Object(fields) if !fields.is_empty() => {
            for (key, value) in fields {
                let key = if at.is_empty() {
                    key.clone()
                } else {
                    format!("{at}.{key}")
                };
                leaves(value, &key, keys);
            }
        }
        _ => keys.push(at.to_owned()),
    }
}

#[test]
fn every_setting_the_file_keeps_has_a_key() {
    let file = serde_json::to_value(Settings::default()).unwrap();
    let mut kept = Vec::new();
    leaves(&file, "", &mut kept);
    // Each protocol's is listed for the protocols there are.
    kept.retain(|key| key != LOOK_WITH);
    kept.sort();
    let mut keys: Vec<String> = all(&[]).into_iter().map(|f| f.key.into_owned()).collect();
    keys.sort();
    assert_eq!(keys, kept);
}

#[test]
fn looking_with_each_protocol_is_listed_where_settings_shows_it() {
    let listed = all(&[Protocol::Chromecast, Protocol::Plays, Protocol::Dlna]);
    let on = |pane: &str| -> Vec<(String, String)> {
        (listed.iter())
            .filter(|field| field.pane == pane)
            .map(|field| (field.key.to_string(), field.title.to_string()))
            .collect()
    };
    let row = |key: &str, title: &str| (key.to_owned(), title.to_owned());
    assert_eq!(
        on("Casting"),
        [
            row("casting.look_with.Chromecast", "Chromecast"),
            row("casting.look_with.DLNA", "DLNA"),
            row(
                "casting.draw_text_subtitles",
                "Always draw text subtitles into the video"
            ),
        ]
    );
    assert_eq!(
        on("Plays on Plays").last(),
        Some(&row("casting.look_with.Plays", "Look for other Plays"))
    );
    let without = all(&[]);
    assert_eq!(without.len() + 3, listed.len(), "each once");
    assert!(
        without
            .iter()
            .all(|field| !field.key.starts_with(LOOK_WITH))
    );
}

/// The palette lists settings by title alone, with their pane beside it.
#[test]
fn no_two_settings_have_the_same_title() {
    let mut titles: Vec<_> = all(&[Protocol::Chromecast, Protocol::Plays, Protocol::Dlna])
        .into_iter()
        .map(|field| field.title)
        .collect();
    titles.sort();
    let twice = titles.windows(2).find(|pair| pair[0] == pair[1]);
    assert_eq!(twice, None);
}

/// The menu bar lists these too, so none can be missing.
#[test]
fn every_way_to_tone_map_is_offered_by_name_in_turn() {
    let offered: Vec<Tone> = TONE_MAPPINGS.iter().map(|(tone, _)| *tone).collect();
    assert_eq!(offered, Tone::all().collect::<Vec<_>>());
}

#[test]
fn the_seek_bars_settings_are_on_playback_together() {
    let seek_bar = [
        "seek_preview",
        "chapter_marks",
        "time.precision",
        "time.duration",
        "time.ends",
    ];
    let fields = all(&[]);
    let at = fields.iter().position(|f| f.key == seek_bar[0]).unwrap();
    let together: Vec<(&str, &str)> = fields[at..at + seek_bar.len()]
        .iter()
        .map(|field| (field.key.as_ref(), field.pane))
        .collect();
    assert_eq!(together, seek_bar.map(|key| (key, "Playback")));
    // The arrow keys' step is in the group before it.
    let step = fields.iter().position(|f| f.key == "seek_step_seconds");
    assert!(step.unwrap() < at);
}

#[test]
fn takes_whether_subtitles_show_after_going_back() {
    let (settings, field) = (Settings::default(), find("recap_subtitles", &[]).unwrap());
    assert!(settings.recap_subtitles);
    let off = with(&settings, &field, json!(false), &[]).unwrap();
    assert!(!off.recap_subtitles);
    assert!(with(&settings, &field, json!("sometimes"), &[]).is_err());
}

#[test]
fn takes_whether_the_seek_bar_previews_frames() {
    let (settings, field) = (Settings::default(), find("seek_preview", &[]).unwrap());
    assert!(settings.seek_preview);
    assert!(
        !with(&settings, &field, json!(false), &[])
            .unwrap()
            .seek_preview
    );
    assert!(with(&settings, &field, json!("sometimes"), &[]).is_err());
}

#[test]
fn takes_whether_other_plays_cast_here_and_the_name_they_see() {
    let settings = Settings::default();
    assert!(!settings.casting.receive, "off till it's turned on");
    assert_eq!(settings.casting.receive_name, "");
    let receive = find("casting.receive", &[]).unwrap();
    assert!(
        with(&settings, &receive, json!(true), &[])
            .unwrap()
            .casting
            .receive
    );
    assert!(with(&settings, &receive, json!("yes"), &[]).is_err());

    let name = find("casting.receive_name", &[]).unwrap();
    let named = |value: Value| with(&settings, &name, value, &[]).map(|s| s.casting.receive_name);
    assert_eq!(named(json!("  Den  ")).unwrap(), "Den", "trimmed");
    assert_eq!(named(json!("")).unwrap(), "");
    let longest = "é".repeat(MAX_NAME_BYTES / 2) + "x";
    assert_eq!(named(json!(longest)).unwrap(), longest);
    for refused in [
        json!("é".repeat(MAX_NAME_BYTES / 2 + 1)),
        json!("Den\nTwo"),
        json!("Den\u{0}"),
        json!("\u{202e}Den"),
        json!("Den\u{2069}"),
        json!(7),
        Value::Null,
    ] {
        let why = named(refused.clone()).unwrap_err();
        assert_eq!(
            why,
            "casting.receive_name is a name of 63 bytes at most, with no control characters or \
             ones that turn text around, or \"\"",
            "{refused}"
        );
    }
}

#[test]
fn a_name_typed_is_fitted_as_settings_take_it() {
    assert_eq!(fitted_name("  Den  "), "Den");
    assert_eq!(fitted_name("Den\tTV"), "DenTV", "no control characters");
    assert_eq!(fitted_name("\u{1f} Den"), "Den", "trimmed of what's left");
    assert_eq!(
        fitted_name("\u{202e}Den\u{2066}"),
        "Den",
        "nothing that turns text around"
    );
    assert_eq!(fitted_name(""), "");
    assert_eq!(
        fitted_name(&"a".repeat(64)),
        "a".repeat(63),
        "as long as a name is"
    );
    let long = "é".repeat(40);
    let cut = fitted_name(&long);
    assert_eq!(cut.len(), 62, "at a character's end");
    assert_eq!(
        fitted_name(&format!("{} x", "a".repeat(62))),
        "a".repeat(62),
        "and trimmed"
    );
}

/// A name fitted once is fitted: fitting it again keeps it as it is.
#[hegel::test(test_cases = 300)]
fn a_name_fitted_is_fitted_again_as_it_is(tc: hegel::TestCase) {
    let name = fitted_name(&tc.draw(hegel::generators::text().max_size(120)));
    assert_eq!(fitted_name(&name), name);
}

/// Whatever is typed, fitted, other Plays show as it is.
#[hegel::test(test_cases = 300)]
fn whatever_is_typed_fitted_is_shown_by_other_plays_as_it_is(tc: hegel::TestCase) {
    let typed: String = tc.draw(hegel::one_of!(
        hegel::generators::text().max_size(120),
        hegel::generators::from_regex("[a \\u202a-\\u202e\\u2066-\\u2069\\t]{0,80}")
            .fullmatch(true),
    ));
    let name = fitted_name(&typed);
    assert_eq!(network::shown_name(&name), name);
}

/// Whatever is typed, fitted, Settings take as it is.
#[hegel::test(test_cases = 300)]
fn whatever_is_typed_fitted_is_a_name_settings_take_as_it_is(tc: hegel::TestCase) {
    let typed: String = tc.draw(hegel::generators::text().max_size(120));
    let name = fitted_name(&typed);
    let field = find("casting.receive_name", &[]).unwrap();
    let taken = with(&Settings::default(), &field, json!(name), &[]);
    assert_eq!(taken.map(|s| s.casting.receive_name), Ok(name));
}

#[test]
fn takes_whether_a_blur_of_the_cover_fills_a_sounds_block() {
    let settings = Settings::default();
    let field = find("music_mode.cover_background", &[]).unwrap();
    assert!(settings.music_mode.cover_background);
    let off = with(&settings, &field, json!(false), &[]).unwrap();
    assert!(!off.music_mode.cover_background);
    assert_eq!(
        off.music_mode.show_quality,
        settings.music_mode.show_quality
    );
    assert!(with(&settings, &field, json!("sometimes"), &[]).is_err());
}

#[test]
fn takes_how_several_files_open() {
    let (settings, field) = (Settings::default(), find("several_files", &[]).unwrap());
    let set = |value: Value| with(&settings, &field, value, &[]).unwrap();
    for (name, several) in [
        ("together", SeveralFiles::Together),
        ("playlist", SeveralFiles::Playlist),
        ("windows", SeveralFiles::Windows),
    ] {
        assert_eq!(set(json!(name)).several_files, several);
    }
}

#[test]
fn takes_how_the_time_shows() {
    let settings = Settings::default();
    let set = |key: &str, value: Value| {
        let field = find(key, &[]).unwrap();
        with(&settings, &field, value, &[]).unwrap().time
    };
    assert_eq!(
        settings.time,
        TimeShown {
            precision: TimePrecision::Seconds,
            duration: TimeDuration::Total,
            ends: false,
        }
    );
    for (name, precision) in [
        ("seconds", TimePrecision::Seconds),
        ("milliseconds", TimePrecision::Milliseconds),
        ("frames", TimePrecision::Frames),
    ] {
        assert_eq!(set("time.precision", json!(name)).precision, precision);
    }
    assert_eq!(
        set("time.duration", json!("left")).duration,
        TimeDuration::Left
    );
    assert_eq!(
        set("time.duration", json!("total")).duration,
        TimeDuration::Total
    );
    assert!(set("time.ends", json!(true)).ends);
}

#[test]
fn takes_which_block_has_the_focus_and_how_much_of_a_files_name_shows() {
    let settings = Settings::default();
    let set = |key: &str, value: Value| {
        let field = find(key, &[]).unwrap();
        with(&settings, &field, value, &[]).unwrap()
    };
    assert_eq!(
        set("block_focus", json!("clicked")).block_focus,
        BlockFocus::Clicked
    );
    assert_eq!(
        set("file_names", json!("no_extension")).file_names,
        FileNames::NoExtension
    );
    assert!(!set("file_details", json!(false)).file_details);
    assert!(set("mark_block_in_front", json!(true)).mark_block_in_front);
}

#[test]
fn takes_how_wide_the_controls_are() {
    let settings = Settings::default();
    assert_eq!(settings.controls_size, ControlsSize::Full, "as they start");
    let field = find("controls_size", &[]).unwrap();
    let compact = with(&settings, &field, json!("compact"), &[]).unwrap();
    assert_eq!(compact.controls_size, ControlsSize::Compact);
    let full = with(&compact, &field, json!("full"), &[]).unwrap();
    assert_eq!(full.controls_size, ControlsSize::Full);
    assert!(with(&settings, &field, json!("tiny"), &[]).is_err());
}

#[test]
fn the_menu_bar_icon_and_leaving_the_dock_are_off_until_set() {
    let settings = Settings::default();
    assert!(!settings.menu_bar_icon && !settings.hide_from_dock);
    let set = |key: &str, value: Value| {
        with(&settings, &find(key, &[]).unwrap(), value, &[]).map(|set| {
            let Settings {
                menu_bar_icon,
                hide_from_dock,
                ..
            } = set;
            (menu_bar_icon, hide_from_dock)
        })
    };
    assert_eq!(set("menu_bar_icon", json!(true)).unwrap(), (true, false));
    assert_eq!(set("hide_from_dock", json!(true)).unwrap(), (false, true));
    assert!(set("hide_from_dock", json!("always")).is_err());
}

#[test]
fn takes_what_the_window_offers() {
    let settings = Settings::default();
    let fonts = ["Menlo".to_owned()];
    let set = |key: &str, value: Value| {
        let field = find(key, &[Protocol::Chromecast]).unwrap();
        with(&settings, &field, value, &fonts).unwrap()
    };
    assert!(!set("autoplay", json!(false)).autoplay);
    assert_eq!(set("theme", json!("dark")).theme, ThemeMode::Dark);
    assert_eq!(
        set("icon_color", json!("purple")).icon_color,
        IconColor::Purple
    );
    assert_eq!(set("columns", json!(3)).columns, 3);
    assert_eq!(set("seek_step_seconds", json!(30)).seek_step_seconds, 30);
    let recording = set("live_recording_megabytes", json!(0));
    assert_eq!(
        (
            recording.live_recording_megabytes,
            recording.live_recording()
        ),
        (0, 0)
    );
    let recording = set("live_recording_megabytes", json!(512));
    assert_eq!(recording.live_recording(), 512 * 1024 * 1024);
    assert!(Settings::default().play_next_episode);
    assert!(!set("play_next_episode", json!(false)).play_next_episode);
    assert!(Settings::default().next_episode_countdown);
    assert!(!set("next_episode_countdown", json!(false)).next_episode_countdown);
    assert!(Settings::default().bring_back_windows);
    assert!(!set("bring_back_windows", json!(false)).bring_back_windows);
    assert!(Settings::default().empty_window_at_launch);
    assert!(!set("empty_window_at_launch", json!(false)).empty_window_at_launch);
    assert!(Settings::default().quit_with_last_window);
    assert!(!set("quit_with_last_window", json!(false)).quit_with_last_window);
    assert_eq!(set("master_volume", json!(0.25)).master_volume, 0.25);
    for (name, visualizer) in [("none", Visualizer::None), ("wave", Visualizer::Wave)] {
        let set = set("music_mode.visualizer", json!(name)).music_mode;
        assert_eq!(set.visualizer, visualizer);
    }
    assert!(
        !set("music_mode.show_quality", json!(false))
            .music_mode
            .show_quality
    );
    assert_eq!(set("subtitles.size", json!(1.5)).subtitles.size, 1.5);
    assert_eq!(
        set("screenshots.jpeg_quality", json!(70))
            .screenshots
            .jpeg_quality,
        70
    );
    assert_eq!(
        set("subtitles.color", json!("#ffd60a")).subtitles.color,
        Rgb(0xffd60a)
    );
    assert_eq!(
        set("subtitles.font", json!("Menlo")).subtitles.font,
        "Menlo"
    );
    assert_eq!(set("subtitles.font", json!("")).subtitles.font, "");
    let folder = std::env::temp_dir().join("plays-shots");
    assert_eq!(
        set("screenshots.folder", json!(folder)).screenshots.folder,
        Some(folder)
    );
    assert_eq!(
        set("audio_output.device", json!({"id": "desk", "name": "Desk"}))
            .audio_output
            .device,
        Some(AudioDevice {
            id: "desk".into(),
            name: "Desk".into(),
        })
    );
    let keys = set("hotkeys", json!({"block.playback.play_pause": ["alt-p"]})).hotkeys;
    assert_eq!(keys.0["block.playback.play_pause"], ["alt-p"]);
    let looking = set("casting.look_with.Chromecast", json!(false)).casting;
    assert!(!looking.looks_with(Protocol::Chromecast));
    assert!(looking.looks_with(Protocol::Dlna), "the others left be");
    let unset = set("screenshots.folder", Value::Null);
    assert_eq!(unset.screenshots.folder, None::<PathBuf>);
    assert_eq!(
        set("languages.audio", json!(["Japanese", "en", " FRA ", "eng"]))
            .languages
            .audio,
        ["jpn", "eng", "fre"],
        "by name or code, kept by code, once each"
    );
    assert_eq!(
        set("languages.subtitles", json!(["de"]))
            .languages
            .subtitles,
        ["ger"]
    );
    assert!(
        set("languages.subtitles", json!([]))
            .languages
            .subtitles
            .is_empty()
    );
}

#[cfg(unix)]
#[test]
fn a_folder_whose_name_isnt_text_is_taken_as_its_address() {
    let field = find("screenshots.folder", &[]).unwrap();
    let address = json!("file:///tmp/shots%FF");
    let set = with(&Settings::default(), &field, address, &[]).unwrap();
    let folder = std::ffi::OsStr::from_bytes(b"/tmp/shots\xff");
    assert_eq!(set.screenshots.folder, Some(folder.into()));
}

#[test]
fn turns_the_rest_away_saying_what_it_takes() {
    let settings = Settings::default();
    let fonts = ["Menlo".to_owned()];
    let set = |key: &str, value: Value| {
        let field = find(key, &[]).unwrap();
        with(&settings, &field, value, &fonts).unwrap_err()
    };
    assert_eq!(set("autoplay", json!("yes")), "autoplay is true or false");
    assert_eq!(
        set("theme", json!("purple")),
        r#"theme is one of "system", "dark", "light""#
    );
    assert_eq!(
        set("icon_color", json!("teal")),
        r#"icon_color is one of "pink", "red", "orange", "yellow", "green", "blue", "purple", "grey", "black", "white""#
    );
    assert_eq!(set("columns", json!(7)), "columns is one of 0, 1, 2, 3, 4");
    assert_eq!(
        set("seek_step_seconds", json!(7)),
        "seek_step_seconds is one of 5, 10, 30, 60"
    );
    assert_eq!(
        set("live_recording_megabytes", json!(100)),
        "live_recording_megabytes is one of 0, 512, 1024, 2048, 4096, 8192"
    );
    assert_eq!(
        set("several_files", json!("shuffled")),
        r#"several_files is one of "playlist", "together", "windows""#
    );
    assert_eq!(
        set("subtitles.size", json!(3.0)),
        "subtitles.size is a number from 0.5 to 2"
    );
    assert_eq!(
        set("master_volume", json!("loud")),
        "master_volume is a number from 0 to 1"
    );
    assert!(
        set("subtitles.color", json!("#123456"))
            .starts_with(r##"subtitles.color is one of "#ffffff""##),
        "a color the window doesn't offer"
    );
    assert_eq!(
        set("subtitles.font", json!("Comic Sans")),
        r#"subtitles.font is a font this system has, or "" for the system's own"#
    );
    assert_eq!(
        set("screenshots.folder", json!("shots")),
        "screenshots.folder is a folder's full path, or null for Pictures"
    );
    assert_eq!(
        set("screenshots.folder", json!("https://example.com/shots")),
        "screenshots.folder is a folder's full path, or null for Pictures"
    );
    assert_eq!(
        set("audio_output.device", json!("desk")),
        "audio_output.device is an output, {id, name}, or null for the system's default"
    );
    assert!(
        set("audio_output.device", json!({"id": "desk"}))
            .starts_with("audio_output.device can't be that: missing field `name`"),
        "an output with no name"
    );
    assert!(
        set("screenshots.jpeg_quality", json!(70.5))
            .starts_with("screenshots.jpeg_quality can't be that"),
        "a quality between whole numbers"
    );
    assert_eq!(
        set("hotkeys", json!(["cmd-p"])),
        "hotkeys is the shortcuts changed, by command"
    );
    let languages =
        r#"languages.audio is a list of languages by name or code, like ["English", "fr"]"#;
    for wrong in [
        json!("English"),
        json!(["English", "Elvish"]),
        json!([1]),
        json!(null),
    ] {
        assert_eq!(set("languages.audio", wrong.clone()), languages, "{wrong}");
    }
}

#[test]
fn takes_a_choice_for_each_screen_by_its_name() {
    let settings = Settings::default();
    let field = find("screen_speakers", &[]).unwrap();
    let set = |value: Value| with(&settings, &field, value, &[]);
    let screens = set(json!({
        "DELL P2715Q": "never",
        "LG TV": "always",
        "Studio Display": "default",
    }))
    .unwrap();
    let picked = |name: &str| screens.speakers_of_screen(name);
    assert_eq!(picked("DELL P2715Q"), ScreenSpeakers::Never);
    assert_eq!(picked("LG TV"), ScreenSpeakers::Always);
    assert_eq!(picked("Studio Display"), ScreenSpeakers::Default);
    assert_eq!(picked("Projector"), ScreenSpeakers::Default, "one not set");
    for wrong in [
        json!(["DELL P2715Q"]),
        json!({"DELL P2715Q": "off"}),
        json!({"DELL P2715Q": false}),
    ] {
        assert_eq!(
            set(wrong.clone()).err().as_deref(),
            Some(
                "screen_speakers is a choice for each screen, by its name: default, never or always"
            ),
            "{wrong}"
        );
    }
}

#[test]
fn takes_a_preset_of_the_equalizer_or_none() {
    let mut settings = Settings::default();
    let own = media::Bands::FLAT.with_gain(0, 1.5);
    settings.equalizer_presets.insert("Kitchen".to_owned(), own);
    let field = find("equalizer", &[]).unwrap();
    let set = |value: Value| with(&settings, &field, value, &[]).map(|s| s.equalizer);
    assert_eq!(set(json!("Rock")), Ok(Some("Rock".to_owned())));
    assert_eq!(set(json!("KITCHEN")), Ok(Some("Kitchen".to_owned())));
    assert_eq!(set(Value::Null), Ok(None));
    for wrong in [json!("Polka"), json!(""), json!(true), json!({"on": true})] {
        assert_eq!(
            set(wrong.clone()).unwrap_err(),
            "equalizer is a preset of the equalizer, like \"Rock\", or null for none",
            "{wrong}"
        );
    }
}

#[test]
fn takes_presets_with_a_gain_for_each_band() {
    let field = find("equalizer_presets", &[]).unwrap();
    let set =
        |value: Value| with(&Settings::default(), &field, value, &[]).map(|s| s.equalizer_presets);
    let mut gains = [0.0; 10];
    gains[9] = -12.0;
    let taken = set(json!({"Kitchen": gains})).unwrap();
    assert_eq!(taken["Kitchen"].gains()[9], -12.0);
    assert!(set(json!({})).unwrap().is_empty());
    for wrong in [
        json!([gains]),
        json!({"Kitchen": [1, 2, 3]}),
        json!({"Kitchen": [0, 0, 0, 0, 0, 0, 0, 0, 0, 12.5]}),
        json!({"Kitchen": [0, 0, 0, 0, 0, 0, 0, 0, 0, "loud"]}),
        json!({"Kitchen": null}),
        json!({"Rock": gains}),
        json!({" Kitchen": gains}),
        json!({"": gains}),
    ] {
        let refused = set(wrong.clone()).unwrap_err();
        assert_eq!(
            refused,
            "equalizer_presets is the gains of 10 bands for each preset by its name, each from \
             -12 to 12",
            "{wrong}"
        );
    }
}

#[test]
fn reads_a_setting_by_its_key() {
    let mut settings = Settings::default();
    settings.subtitles.size = 1.5;
    assert_eq!(get(&settings, "subtitles.size"), json!(1.5));
    assert_eq!(get(&settings, "theme"), json!("system"));
    assert_eq!(get(&settings, "audio_output.device"), Value::Null);
    assert_eq!(
        get(&settings, "casting.look_with.Chromecast"),
        json!(true),
        "a protocol left out looks"
    );
    settings
        .casting
        .look_with
        .insert(Protocol::Chromecast, false);
    assert_eq!(get(&settings, "casting.look_with.Chromecast"), json!(false));
}

#[test]
fn tells_which_settings_differ_in_their_order() {
    let old = Settings::default();
    let mut new = old.clone();
    assert!(changed(&old, &new, &[Protocol::Chromecast]).is_empty());
    new.subtitles.size += 1.0;
    new.autoplay = !new.autoplay;
    new.casting.look_with.insert(Protocol::Chromecast, false);
    assert_eq!(
        changed(&old, &new, &[Protocol::Chromecast]),
        ["autoplay", "subtitles.size", "casting.look_with.Chromecast"]
    );
    assert_eq!(
        changed(&old, &new, &[]),
        ["autoplay", "subtitles.size"],
        "a protocol not looked with isn't a setting"
    );
}

/// Telling what changed converts each side once, not once a key: every
/// change, a slider's each step among them, is told while a client
/// listens.
#[test]
fn tells_what_changed_converting_each_side_once() {
    let converted = || CONVERTED.with(std::cell::Cell::get);
    let old = Settings::default();
    let mut new = old.clone();
    new.subtitles.size += 1.0;
    let before = converted();
    assert_eq!(
        changed(&old, &new, &[Protocol::Chromecast]),
        ["subtitles.size"]
    );
    assert_eq!(converted() - before, 2, "once each");
    // Unchanged, the same: none told.
    let before = converted();
    assert!(changed(&old, &old, &[Protocol::Chromecast]).is_empty());
    assert_eq!(converted() - before, 2);
    // Read once, any number of keys.
    let values = Values::of(&new);
    let before = converted();
    assert_eq!(values.get("subtitles.size"), json!(new.subtitles.size));
    assert_eq!(values.get("casting.look_with.Chromecast"), json!(true));
    assert_eq!(values.get("no.such.key"), Value::Null);
    assert_eq!(converted(), before);
}

#[test]
fn a_pattern_is_a_line_of_so_many_characters() {
    let field = find("playlist_rows.pattern", &[]).unwrap();
    let settings = Settings::default();
    for taken in ["", "{artist} – {title}", "{no} such tag", &"é".repeat(200)] {
        let changed = with(&settings, &field, json!(taken), &[]).unwrap();
        assert_eq!(changed.playlist_rows.pattern, taken);
    }
    for refused in [
        json!("{title}\n{artist}"),
        json!("é".repeat(201)),
        json!(3),
        Value::Null,
    ] {
        let why = with(&settings, &field, refused.clone(), &[]).unwrap_err();
        assert!(why.contains("{album_artist}"), "{refused}: {why}");
    }
}
