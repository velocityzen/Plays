use std::fs;

use gpui::TestAppContext;

use super::*;

/// A settings file of a test's own, holding `text`.
fn file(name: &str, text: &str) -> PathBuf {
    let path = files::test_folder(&format!("settings-{name}")).join("settings.json");
    files::write_whole(&path, text.as_bytes()).unwrap();
    path
}

/// The fields serde reads `T` for, as it names them to what it reads
/// from, whatever `T` writes.
fn fields_read<T: DeserializeOwned>() -> &'static [&'static str] {
    use serde::de::{Error as _, Visitor, value::Error};

    struct Names<'a>(&'a mut &'static [&'static str]);

    impl<'de> serde::Deserializer<'de> for Names<'_> {
        type Error = Error;

        fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Error> {
            Err(Error::custom("not a struct"))
        }

        fn deserialize_struct<V: Visitor<'de>>(
            self,
            _: &'static str,
            fields: &'static [&'static str],
            _: V,
        ) -> Result<V::Value, Error> {
            *self.0 = fields;
            Err(Error::custom("named"))
        }

        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes
            byte_buf option unit unit_struct newtype_struct seq tuple tuple_struct map enum
            identifier ignored_any
        }
    }

    let mut fields: &'static [&'static str] = &[];
    let _ = T::deserialize(Names(&mut fields));
    assert!(
        !fields.is_empty(),
        "{} is read as a struct",
        std::any::type_name::<T>()
    );
    fields
}

/// Every setting read from a file is exported, so that an export imports
/// as it was: each in Settings and in those of its settings that are
/// settings of their own.
#[test]
fn every_setting_read_is_exported() {
    let exported: Value = serde_json::from_str(&Settings::default().to_json()).unwrap();
    let nested = [
        ("", fields_read::<Settings>()),
        ("audio_output", fields_read::<AudioOutputSettings>()),
        ("casting", fields_read::<CastingSettings>()),
        ("languages", fields_read::<Languages>()),
        ("music_mode", fields_read::<MusicMode>()),
        ("over_video", fields_read::<OverVideo>()),
        ("screenshots", fields_read::<ScreenshotSettings>()),
        ("subtitles", fields_read::<SubtitleStyle>()),
    ];
    for (at, fields) in nested {
        let object = if at.is_empty() {
            &exported
        } else {
            &exported[at]
        };
        for field in fields {
            assert!(object.get(field).is_some(), "{at}.{field} isn't exported");
        }
    }
}

/// What was kept of a settings file read with something wrong in it.
fn kept_aside(path: &Path) -> Option<String> {
    fs::read_to_string(files::with_suffix(path, ".bad")).ok()
}

#[test]
fn a_bad_value_costs_only_itself() {
    let text = r#"{
            "master_volume": 0.5,
            "theme": "purple",
            "subtitles": { "color": "red", "size": 1.5 },
            "hotkeys": { "block.playback.play_pause": 7, "block.playback.loop.toggle": ["alt-l"] }
        }"#;
    let path = file("bad-value", text);
    let settings = Settings::load_from(&path);
    let default = Settings::default();
    assert_eq!(settings.master_volume, 0.5);
    assert_eq!(settings.theme, default.theme);
    assert_eq!(settings.subtitles.color, default.subtitles.color);
    assert_eq!(settings.subtitles.size, 1.5);
    assert_eq!(
        settings.hotkeys.keys("block.playback.play_pause"),
        default.hotkeys.keys("block.playback.play_pause")
    );
    assert_eq!(
        settings.hotkeys.keys("block.playback.loop.toggle"),
        ["alt-l"]
    );
    assert_eq!(kept_aside(&path).as_deref(), Some(text), "the file kept");
    let Ok(Value::Object(fields)) = serde_json::from_str(text) else {
        panic!("an object");
    };
    let (_, mut unread) = leniently::<Settings>(fields);
    unread.sort();
    assert_eq!(
        unread,
        [
            "hotkeys.block.playback.play_pause",
            "subtitles.color",
            "theme"
        ]
    );
}

#[test]
fn a_file_half_written_is_kept_aside() {
    let text = r#"{ "master_volume": 0.5, "the"#;
    let path = file("half", text);
    assert_eq!(Settings::load_from(&path), Settings::default());
    assert_eq!(kept_aside(&path).as_deref(), Some(text));
}

#[test]
fn a_file_not_all_utf8_is_read_as_near_as_it_can_be_and_kept_aside() {
    // A folder named in another encoding: each setting reads, the folder
    // as near as it can be, though saving it would lose the name.
    let bytes = b"{ \"master_volume\": 0.5, \"screenshots\": { \"folder\": \"/f\xf6to\" } }";
    let path = file("not-utf8", "");
    files::write_whole(&path, bytes).unwrap();
    let settings = Settings::load_from(&path);
    assert_eq!(settings.master_volume, 0.5);
    assert_eq!(
        settings.screenshots.folder.as_deref(),
        Some(Path::new("/f\u{fffd}to"))
    );
    assert_eq!(fs::read(files::with_suffix(&path, ".bad")).unwrap(), bytes);
}

#[test]
fn a_file_from_a_later_plays_is_kept_aside() {
    let text = r#"{ "version": 99, "master_volume": 0.5 }"#;
    let path = file("later", text);
    assert_eq!(Settings::load_from(&path).master_volume, 0.5);
    assert_eq!(kept_aside(&path).as_deref(), Some(text));
}

#[test]
fn a_good_file_is_read_as_it_is() {
    let settings = Settings {
        master_volume: 0.25,
        ..Settings::default()
    };
    let json = settings.to_json();
    assert!(
        json.starts_with(&format!("{{\n  \"version\": {VERSION},")),
        "{json}"
    );
    let path = file("good", &json);
    assert_eq!(Settings::load_from(&path), settings);
    assert_eq!(kept_aside(&path), None);
    // As are ones from before there was a version.
    let path = file("first", r#"{ "master_volume": 0.25 }"#);
    assert_eq!(Settings::load_from(&path), settings);
    assert_eq!(kept_aside(&path), None);
}

#[test]
fn the_settings_file_keeps_which_block_has_the_focus_as_block_focus() {
    let settings = Settings {
        block_focus: BlockFocus::Clicked,
        ..Settings::default()
    };
    let json = settings.to_json();
    assert!(json.contains(r#""block_focus": "clicked""#), "{json}");
    assert!(!json.contains("front_block"), "{json}");
    let path = file("block-focus", &json);
    assert_eq!(Settings::load_from(&path).block_focus, BlockFocus::Clicked);
    // Its old name is no setting's: left out, the file isn't kept aside.
    let path = file("front-block", r#"{ "front_block": "clicked" }"#);
    assert_eq!(Settings::load_from(&path), Settings::default());
    assert_eq!(kept_aside(&path), None);
}

#[test]
fn the_settings_file_keeps_what_the_time_shows_after_where_it_is_as_its_duration() {
    let settings = Settings {
        time: TimeShown {
            duration: TimeDuration::Left,
            ..TimeShown::default()
        },
        ..Settings::default()
    };
    let json = settings.to_json();
    assert!(json.contains(r#""duration": "left""#), "{json}");
    assert!(!json.contains(r#""length""#), "{json}");
    let path = file("time-duration", &json);
    assert_eq!(Settings::load_from(&path).time.duration, TimeDuration::Left);
    // Its old name is no setting's: left out, the file isn't kept aside.
    let path = file("time-length", r#"{ "time": { "length": "left" } }"#);
    assert_eq!(Settings::load_from(&path), Settings::default());
    assert_eq!(kept_aside(&path), None);
}

#[test]
fn the_settings_file_keeps_whether_the_seek_bar_previews_frames() {
    assert!(Settings::default().seek_preview, "on to start with");
    let settings = Settings {
        seek_preview: false,
        ..Settings::default()
    };
    let json = settings.to_json();
    assert!(json.contains(r#""seek_preview": false"#), "{json}");
    let path = file("seek-preview", &json);
    assert!(!Settings::load_from(&path).seek_preview);
    // Left out, it's on; a value it can't take leaves it on.
    let path = file("seek-preview-left-out", r#"{ "chapter_marks": false }"#);
    assert!(Settings::load_from(&path).seek_preview);
    let path = file("seek-preview-bad", r#"{ "seek_preview": "sometimes" }"#);
    assert!(Settings::load_from(&path).seek_preview);
}

#[test]
fn the_settings_file_keeps_whether_a_blur_of_the_cover_fills_a_sounds_block() {
    assert!(
        Settings::default().music_mode.cover_background,
        "on to start with"
    );
    let mut settings = Settings::default();
    settings.music_mode.cover_background = false;
    let json = settings.to_json();
    assert!(json.contains(r#""cover_background": false"#), "{json}");
    let path = file("cover-background", &json);
    assert!(!Settings::load_from(&path).music_mode.cover_background);
    // Left out, it's on; a value it can't take leaves it on, and the rest
    // of Music Mode as the file has it.
    for (name, text) in [
        (
            "cover-background-left-out",
            r#"{ "music_mode": { "show_quality": false } }"#,
        ),
        (
            "cover-background-bad",
            r#"{ "music_mode": { "cover_background": "sometimes", "show_quality": false } }"#,
        ),
    ] {
        let read = Settings::load_from(&file(name, text)).music_mode;
        assert!(read.cover_background && !read.show_quality, "{name}");
    }
}

#[test]
fn exported_settings_import_as_they_were() {
    let settings = Settings {
        master_volume: 0.25,
        theme: ThemeMode::Dark,
        ..Settings::default()
    };
    let imported = Settings::import(&settings.to_json()).unwrap();
    assert_eq!(imported, settings);
}

#[test]
fn imports_take_the_defaults_for_what_they_leave_out() {
    let imported = Settings::import(r#"{ "master_volume": 0.5 }"#).unwrap();
    assert_eq!(imported.master_volume, 0.5);
    assert_eq!(imported.theme, Settings::default().theme);
}

#[test]
fn volumes_in_the_file_are_read_as_full_at_most() {
    let imported = Settings::import(r#"{ "default_volume": 3.0, "master_volume": 5.0 }"#).unwrap();
    assert_eq!(
        (imported.default_volume(), imported.master_volume()),
        (1.0, 1.0)
    );
    let path = file(
        "volumes",
        r#"{ "default_volume": -0.5, "master_volume": -2.0 }"#,
    );
    let loaded = Settings::load_from(&path);
    assert_eq!(
        (loaded.default_volume(), loaded.master_volume()),
        (0.0, 0.0)
    );
    let within = Settings::import(r#"{ "default_volume": 0.3, "master_volume": 0.6 }"#).unwrap();
    assert_eq!(
        (within.default_volume(), within.master_volume()),
        (0.3, 0.6)
    );
}

/// A number too big for its setting is left out: read as infinity, it
/// would be saved as nothing, and the file set aside the next time.
#[test]
fn a_number_too_big_for_its_setting_is_left_as_it_starts_out() {
    let imported = Settings::import(r#"{ "hdr_gamma": 1e300, "master_volume": 0.5 }"#).unwrap();
    assert_eq!(imported.hdr_gamma, Settings::default().hdr_gamma);
    assert_eq!(imported.master_volume, 0.5);
}

/// A setting this Plays can't take, as from a later one, leaves just that
/// one as it starts out, as loading does.
#[test]
fn imports_take_what_they_can_read() {
    let imported = Settings::import(
        r#"{ "version": 99, "master_volume": 0.5, "theme": "purple", "subtitles": { "color": "red", "size": 1.5 } }"#,
    )
    .unwrap();
    let default = Settings::default();
    assert_eq!(imported.master_volume, 0.5);
    assert_eq!(imported.theme, default.theme);
    assert_eq!(imported.subtitles.color, default.subtitles.color);
    assert_eq!(imported.subtitles.size, 1.5);
}

#[test]
fn other_files_dont_import() {
    assert!(Settings::import("not json").is_err());
    assert!(Settings::import("[1, 2]").is_err());
    assert!(Settings::import(r#"{ "name": "package", "version": "1.0" }"#).is_err());
}

#[test]
fn missing_fields_fall_back_to_defaults() {
    let settings: Settings =
        serde_json::from_str(r#"{ "master_volume": 0.5, "theme": "light" }"#).unwrap();
    assert_eq!(settings.master_volume, 0.5);
    assert_eq!(settings.theme, ThemeMode::Light);
    assert_eq!(settings.max_resolution, Settings::default().max_resolution);
}

#[test]
fn video_decodes_at_full_resolution_unless_a_limit_is_picked() {
    let full = Settings::default();
    assert_eq!(full.max_resolution, MaxResolution::Original);
    assert_eq!(full.max_resolution.short_side(), None);
    let unsaid = Settings::load_from(&file("resolution-unsaid", "{}"));
    assert_eq!(unsaid.max_resolution, MaxResolution::Original);
    // One it can't read is Full too; one picked is kept.
    let bad = file("resolution-bad", r#"{ "max_resolution": "p4320" }"#);
    assert_eq!(
        Settings::load_from(&bad).max_resolution,
        MaxResolution::Original
    );
    let picked = file("resolution-picked", r#"{ "max_resolution": "p720" }"#);
    let picked = Settings::load_from(&picked).max_resolution;
    assert_eq!(picked.short_side(), Some(720));
}

#[test]
fn tone_mapping_starts_at_auto_and_a_name_it_doesnt_know_is_auto_too() {
    assert_eq!(Settings::default().tone_mapping, Tone::Auto);
    let auto = file("tone-mapping-auto", r#"{ "tone_mapping": "auto" }"#);
    assert_eq!(Settings::load_from(&auto).tone_mapping, Tone::Auto);
    // Auto's old name is read as no other.
    let old = file("tone-mapping-video", r#"{ "tone_mapping": "video" }"#);
    assert_eq!(Settings::load_from(&old).tone_mapping, Tone::Auto);
    let picked = file("tone-mapping-picked", r#"{ "tone_mapping": "reinhard" }"#);
    assert_eq!(
        Settings::load_from(&picked).tone_mapping,
        Tone::Curve(::hdr::ToneCurve::Reinhard)
    );
}

#[test]
fn the_screensaver_starts_after_five_minutes_and_a_minute_at_least() {
    let settings = Settings::default();
    assert!(settings.screensaver);
    assert_eq!(settings.screensaver_after(), Duration::from_secs(5 * 60));
    let read = |minutes: u32| Settings {
        screensaver_minutes: minutes,
        ..Settings::default()
    };
    assert_eq!(read(30).screensaver_after(), Duration::from_secs(30 * 60));
    assert_eq!(read(0).screensaver_after(), Duration::from_secs(60));
}

#[test]
fn reads_the_audio_output() {
    let settings = Settings::default();
    assert_eq!(settings.audio_output.device, None);
    assert!(settings.audio_output.wait_for_device);
    let settings: Settings = serde_json::from_str(
        r#"{ "audio_output": { "device": { "id": "coreaudio:abc", "name": "DAC" } } }"#,
    )
    .unwrap();
    let device = settings.audio_output.device.as_ref().unwrap();
    assert_eq!(
        (device.id.as_str(), device.name.as_str()),
        ("coreaudio:abc", "DAC")
    );
    assert!(settings.audio_output.wait_for_device);
}

#[test]
fn every_protocol_looks_but_those_turned_off() {
    let settings = Settings::default();
    assert!(settings.casting.looks_with(Protocol::Dlna));
    let settings: Settings =
        serde_json::from_str(r#"{ "casting": { "look_with": { "DLNA": false } } }"#).unwrap();
    assert!(!settings.casting.looks_with(Protocol::Dlna));
    assert!(settings.casting.looks_with(Protocol::Chromecast));
}

#[test]
fn reads_and_writes_subtitle_styles() {
    let settings: Settings = serde_json::from_str(
        r##"{ "subtitles": { "color": "#FFD60A", "size": 9, "edge": "shadow" } }"##,
    )
    .unwrap();
    let style = settings.subtitles.clamped();
    assert_eq!(style.color, Rgb(0xffd60a));
    assert_eq!(style.size, 2.0);
    assert_eq!(style.edge, SubtitleEdge::Shadow);
    assert_eq!(style.weight, SubtitleWeight::Medium);
    let json = serde_json::to_string(&settings).unwrap();
    assert!(json.contains(r##""color":"#ffd60a""##), "{json}");
    assert!(serde_json::from_str::<Settings>(r#"{ "subtitles": { "color": "red" } }"#).is_err());
}

#[test]
fn reads_screenshot_settings() {
    let settings: Settings = serde_json::from_str(
        r#"{ "screenshots": { "folder": "/tmp/shots", "format": "jpeg", "jpeg_quality": 7 } }"#,
    )
    .unwrap();
    let shots = &settings.screenshots;
    assert_eq!(shots.folder(), Some(PathBuf::from("/tmp/shots")));
    assert_eq!(shots.format.extension(), "jpg");
    assert_eq!(shots.jpeg_quality(), 50);
    assert!(shots.subtitles);
    // Video with alpha is saved as PNG, which keeps it.
    assert_eq!(shots.format_for(false), ScreenshotFormat::Jpeg);
    assert_eq!(shots.format_for(true), ScreenshotFormat::Png);
    // HDR is kept only in PNGs.
    let keep = ScreenshotSettings {
        hdr: ScreenshotHdr::Keep,
        ..shots.clone()
    };
    assert!(!keep.keeps_hdr());
    assert!(
        ScreenshotSettings {
            format: ScreenshotFormat::Png,
            ..keep
        }
        .keeps_hdr()
    );
}

#[test]
fn picks_columns() {
    let auto = Settings::default();
    assert_eq!(auto.columns_for(1), 1);
    assert_eq!(auto.columns_for(2), 2);
    assert_eq!(auto.columns_for(4), 2);
    assert_eq!(auto.columns_for(5), 3);
    let fixed = Settings {
        columns: 4,
        ..Settings::default()
    };
    assert_eq!(fixed.columns_for(2), 4);
}

#[gpui::test]
fn tests_keep_no_settings_without_a_folder_of_their_own(cx: &mut TestAppContext) {
    assert_eq!(Folder::app(), Folder::default());
    assert_eq!(Settings::load(&Folder::app()), Settings::default());
    cx.update(|cx| assert_eq!(Settings::path(cx), None));
}

#[gpui::test]
fn settings_changed_are_saved_in_the_apps_folder_and_read_back(cx: &mut TestAppContext) {
    let folder = Folder::for_test("settings-saved");
    let path = folder.file(FILE).unwrap();
    cx.update(|cx| {
        cx.set_global(folder.clone());
        cx.set_global(Settings::default());
        assert_eq!(Settings::path(cx).as_ref(), Some(&path));
        Settings::update(cx, Save::Later, |settings| settings.master_volume = 0.5);
        assert!(!path.exists(), "not saved unless asked");
        Settings::update(cx, Save::Now, |settings| settings.resume_files = false);
        assert!(!path.exists(), "saved off the UI thread");
    });
    cx.run_until_parked();
    cx.update(|cx| {
        let saved = Settings::load(&folder);
        assert_eq!(&saved, cx.global::<Settings>());
        assert_eq!((saved.master_volume, saved.resume_files), (0.5, false));
    });
}

#[gpui::test]
fn settings_saved_many_times_in_a_row_are_written_off_the_ui_thread_the_latest_kept(
    cx: &mut TestAppContext,
) {
    let folder = Folder::for_test("settings-in-a-row");
    let path = folder.file(FILE).unwrap();
    cx.update(|cx| {
        cx.set_global(folder.clone());
        cx.set_global(Settings::default());
        // As a key held down does.
        for step in 1..=20_u8 {
            Settings::update(cx, Save::Now, |settings| {
                settings.master_volume = f32::from(step) / 20.0;
            });
        }
        assert!(!path.exists(), "none written on the UI thread");
    });
    cx.run_until_parked();
    assert_eq!(Settings::load(&folder).master_volume, 1.0, "the latest");
    let left: Vec<_> = fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(left, [std::ffi::OsString::from(FILE)]);
}

/// Settings saved now, as their file's about to be shown, are written at
/// once, in place of a save waiting off the UI thread, which isn't then
/// written over them.
#[gpui::test]
fn settings_saved_now_are_written_at_once_and_not_over_by_a_save_waiting(cx: &mut TestAppContext) {
    let folder = Folder::for_test("settings-now");
    let path = folder.file(FILE).unwrap();
    cx.update(|cx| {
        cx.set_global(folder.clone());
        cx.set_global(Settings::default());
        Settings::update(cx, Save::Now, |settings| settings.master_volume = 0.3);
        assert!(!path.exists(), "waiting off the UI thread");
        cx.global_mut::<Settings>().master_volume = 0.7;
        Settings::save_now(cx);
        assert_eq!(Settings::load(&folder).master_volume, 0.7, "at once");
    });
    cx.run_until_parked();
    assert_eq!(
        Settings::load(&folder).master_volume,
        0.7,
        "not written over"
    );
}

#[gpui::test]
fn a_broken_file_is_kept_aside_and_saved_over_whole(cx: &mut TestAppContext) {
    let folder = Folder::for_test("settings-broken");
    let path = folder.file(FILE).unwrap();
    let half = r#"{ "master_volume": 0.5, "the"#;
    files::write_whole(&path, half.as_bytes()).unwrap();
    let settings = Settings::load(&folder);
    assert_eq!(settings, Settings::default());
    cx.update(|cx| {
        cx.set_global(folder.clone());
        cx.set_global(settings);
        Settings::update(cx, Save::Now, |settings| settings.master_volume = 0.75);
    });
    cx.run_until_parked();
    assert_eq!(Settings::load(&folder).master_volume, 0.75);
    assert_eq!(kept_aside(&path).as_deref(), Some(half));
}

#[cfg(unix)]
#[gpui::test]
fn a_file_that_cant_be_read_is_moved_aside_not_saved_over(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    if !files::permissions_hold_here() {
        return;
    }
    let folder = Folder::for_test("settings-unreadable");
    let path = folder.file(FILE).unwrap();
    let text = r#"{ "master_volume": 0.5 }"#;
    files::write_whole(&path, text.as_bytes()).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
    let settings = Settings::load(&folder);
    assert_eq!(settings, Settings::default());
    cx.update(|cx| {
        cx.set_global(folder.clone());
        cx.set_global(settings);
        Settings::update(cx, Save::Now, |settings| settings.master_volume = 0.75);
    });
    cx.run_until_parked();
    assert_eq!(Settings::load(&folder).master_volume, 0.75);
    let aside = files::with_suffix(&path, ".bad");
    fs::set_permissions(&aside, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(kept_aside(&path).as_deref(), Some(text));
}

#[test]
fn each_panel_is_named_by_its_key_and_switched_alone() {
    let alone = [
        (
            Panel::Controls,
            OverVideo {
                controls: true,
                ..OverVideo::NONE
            },
        ),
        (
            Panel::TopBar,
            OverVideo {
                top_bar: true,
                ..OverVideo::NONE
            },
        ),
        (
            Panel::TrackSwitcher,
            OverVideo {
                track_switcher: true,
                ..OverVideo::NONE
            },
        ),
        (
            Panel::Notes,
            OverVideo {
                notes: true,
                ..OverVideo::NONE
            },
        ),
    ];
    assert_eq!(alone.map(|(panel, _)| panel), Panel::ALL);
    for (at, (panel, shown)) in alone.into_iter().enumerate() {
        assert_eq!(shown.visible(), [panel.key()]);
        assert!(shown.shown()[at] && panel.shows(shown));
        assert_eq!(OverVideo::NONE.switched(Some(panel), |on| !on), shown);
        assert_eq!(
            OverVideo::NONE.with(Some(panel), OverVideo::default()),
            shown
        );
    }
}

#[test]
fn panels_shown_by_name_are_those_named_whatever_the_order() {
    for bits in 0..16_u8 {
        let over_video = OverVideo {
            controls: bits & 1 != 0,
            top_bar: bits & 2 != 0,
            track_switcher: bits & 4 != 0,
            notes: bits & 8 != 0,
        };
        let mut visible = over_video.visible();
        assert_eq!(OverVideo::showing(&visible), over_video, "{visible:?}");
        visible.reverse();
        assert_eq!(OverVideo::showing(&visible), over_video, "{visible:?}");
    }
    assert_eq!(
        OverVideo::showing(&["notes", "bars"]),
        OverVideo {
            notes: true,
            ..OverVideo::NONE
        },
        "what it doesn't know passed over"
    );
}

#[test]
fn scaling_is_kept_as_fit_or_fill_as_the_commands_say_and_not_as_it_was() {
    let written = |video_fit| {
        let settings = Settings {
            video_fit,
            ..Settings::default()
        };
        serde_json::to_value(settings).unwrap()["video_fit"].clone()
    };
    assert_eq!(written(VideoFit::Fit), "fit");
    assert_eq!(written(VideoFit::Fill), "fill");
    for fit in VideoFit::ALL {
        assert_eq!(written(fit), fit.key());
    }
    let read = |text: &str| {
        serde_json::from_str::<Settings>(text)
            .map(|s| s.video_fit)
            .ok()
    };
    assert_eq!(read(r#"{ "video_fit": "fit" }"#), Some(VideoFit::Fit));
    assert_eq!(read(r#"{ "video_fit": "fill" }"#), Some(VideoFit::Fill));
    // The old words aren't read: only the setting is lost, back to Fit.
    let path = file(
        "old-fit",
        r#"{ "master_volume": 0.5, "video_fit": "cover" }"#,
    );
    let settings = Settings::load_from(&path);
    assert_eq!(
        (settings.master_volume, settings.video_fit),
        (0.5, VideoFit::Fit)
    );
    assert!(kept_aside(&path).is_some(), "the file kept");
}

#[test]
fn upscaling_starts_smooth_and_is_kept_as_the_commands_say_it() {
    assert_eq!(Settings::default().upscaling, Upscaling::Smooth);
    let written = |upscaling| {
        let settings = Settings {
            upscaling,
            ..Settings::default()
        };
        serde_json::to_value(settings).unwrap()["upscaling"].clone()
    };
    assert_eq!(
        Upscaling::ALL.map(written),
        ["smooth", "sharp", "nearest"].map(Value::from)
    );
    for upscaling in Upscaling::ALL {
        assert_eq!(written(upscaling), upscaling.key());
        assert_eq!(Upscaling::from_key(upscaling.key()), Some(upscaling));
        let text = format!(r#"{{ "upscaling": "{}" }}"#, upscaling.key());
        let read = serde_json::from_str::<Settings>(&text).unwrap();
        assert_eq!(read.upscaling, upscaling);
    }
    // A way Plays has none of: only the setting is lost, back to Smooth.
    assert_eq!(Upscaling::from_key("bicubic"), None);
    let path = file(
        "unknown-upscaling",
        r#"{ "master_volume": 0.5, "upscaling": "bicubic" }"#,
    );
    let settings = Settings::load_from(&path);
    assert_eq!(
        (settings.master_volume, settings.upscaling),
        (0.5, Upscaling::Smooth)
    );
}

#[test]
fn upscaling_steps_round_each_way_from_smooth_through_sharp_to_nearest() {
    use Upscaling::{Nearest, Sharp, Smooth};

    assert_eq!(
        [Smooth, Sharp, Nearest].map(|u| u.step(false)),
        [Sharp, Nearest, Smooth]
    );
    assert_eq!(
        [Smooth, Sharp, Nearest].map(|u| u.step(true)),
        [Nearest, Smooth, Sharp]
    );
    assert_eq!(
        [Smooth, Sharp, Nearest].map(Upscaling::drawn),
        [
            gpui::Upscaling::Smooth,
            gpui::Upscaling::Sharp,
            gpui::Upscaling::Nearest
        ]
    );
}

#[test]
fn deinterlacing_and_deblocking_start_off_and_are_kept_as_the_commands_say_them() {
    let settings = Settings::default();
    assert_eq!(
        (settings.deinterlace, settings.deblocking),
        (false, Deblocking::Off)
    );
    assert_eq!(settings.filters(), filters::Filters::default());
    let written = |deblocking| {
        let settings = Settings {
            deinterlace: true,
            deblocking,
            ..Settings::default()
        };
        let value = serde_json::to_value(settings).unwrap();
        (value["deinterlace"].clone(), value["deblocking"].clone())
    };
    assert_eq!(
        Deblocking::ALL.map(|deblocking| written(deblocking).1),
        ["off", "light", "strong"].map(Value::from)
    );
    for deblocking in Deblocking::ALL {
        assert_eq!(
            written(deblocking),
            (Value::from(true), Value::from(deblocking.key()))
        );
        assert_eq!(Deblocking::from_key(deblocking.key()), Some(deblocking));
        assert_eq!(Deblocking::of(deblocking.filtered()), deblocking);
        let text = format!(
            r#"{{ "deinterlace": true, "deblocking": "{}" }}"#,
            deblocking.key()
        );
        let read = serde_json::from_str::<Settings>(&text).unwrap();
        assert_eq!(
            read.filters(),
            filters::Filters {
                deinterlace: true,
                deblock: deblocking.filtered(),
            }
        );
    }
    // Ways Plays has none of: only those settings are lost, back to off.
    assert_eq!(Deblocking::from_key("medium"), None);
    let path = file(
        "unknown-deblocking",
        r#"{ "master_volume": 0.5, "deinterlace": "yadif", "deblocking": "medium" }"#,
    );
    let settings = Settings::load_from(&path);
    assert_eq!(
        (
            settings.master_volume,
            settings.deinterlace,
            settings.deblocking
        ),
        (0.5, false, Deblocking::Off)
    );
}

#[test]
fn deblocking_steps_round_each_way_from_off_through_light_to_strong() {
    use Deblocking::{Light, Off, Strong};

    assert_eq!(
        [Off, Light, Strong].map(|d| d.step(false)),
        [Light, Strong, Off]
    );
    assert_eq!(
        [Off, Light, Strong].map(|d| d.step(true)),
        [Strong, Off, Light]
    );
    assert_eq!(
        [Off, Light, Strong].map(Deblocking::filtered),
        [
            filters::Deblock::Off,
            filters::Deblock::Light,
            filters::Deblock::Strong
        ]
    );
}

#[test]
fn the_icon_starts_pink_and_is_kept_by_its_color() {
    assert_eq!(Settings::default().icon_color, IconColor::Pink);
    let written = |icon_color| {
        let settings = Settings {
            icon_color,
            ..Settings::default()
        };
        serde_json::to_value(settings).unwrap()["icon_color"].clone()
    };
    let every = fields::ICON_COLORS.map(|(color, _)| color);
    assert_eq!(
        every.map(written),
        [
            "pink", "red", "orange", "yellow", "green", "blue", "purple", "grey", "black", "white"
        ]
        .map(Value::from)
    );
    for color in every {
        let text = format!(r#"{{ "icon_color": {} }}"#, written(color));
        let read = serde_json::from_str::<Settings>(&text).unwrap();
        assert_eq!(read.icon_color, color);
    }
    // A color Plays has none of: only the setting is lost, back to Pink.
    let path = file(
        "unknown-icon-color",
        r#"{ "master_volume": 0.5, "icon_color": "teal" }"#,
    );
    let settings = Settings::load_from(&path);
    assert_eq!(
        (settings.master_volume, settings.icon_color),
        (0.5, IconColor::Pink)
    );
}

/// What `read` gives, and how many times it read something whole.
fn reads<R>(read: impl FnOnce() -> R) -> (R, usize) {
    let before = READS.with(std::cell::Cell::get);
    let read = read();
    (read, READS.with(std::cell::Cell::get) - before)
}

/// Fields of keys Settings doesn't have, as from another app or a later
/// Plays: `count` of them.
fn unknown(count: usize) -> Map<String, Value> {
    (0..count)
        .map(|i| (format!("unknown_{i}"), Value::from(i)))
        .collect()
}

#[test]
fn a_file_that_reads_whole_is_read_at_once() {
    let mut saved = Settings {
        master_volume: 0.5,
        theme: ThemeMode::Dark,
        ..Settings::default()
    };
    saved.subtitles.size = 1.5;
    let path = file("whole", &saved.to_json());
    let (settings, read) = reads(|| Settings::load_from(&path));
    assert_eq!(settings, saved);
    assert_eq!(read, 1);
    assert_eq!(kept_aside(&path), None);
    // Keys it doesn't know too, however many.
    let mut fields = unknown(2000);
    fields.insert("master_volume".into(), Value::from(0.5));
    let ((settings, unread), read) = reads(|| leniently::<Settings>(fields));
    assert_eq!((read, unread.len()), (1, 0));
    assert_eq!(settings.master_volume, 0.5);
}

#[test]
fn values_it_cant_take_are_found_in_halves_the_rest_kept() {
    let mut fields = unknown(1000);
    fields.insert("master_volume".into(), Value::from(0.5));
    fields.insert("theme".into(), Value::from("purple"));
    fields.insert(
        "subtitles".into(),
        serde_json::json!({ "size": 1.5, "color": 7 }),
    );
    let ((settings, unread), read) = reads(|| leniently::<Settings>(fields));
    assert_eq!(unread, ["theme", "subtitles.color"], "in the file's order");
    let default = Settings::default();
    assert_eq!(
        (settings.master_volume, settings.subtitles.size),
        (0.5, 1.5)
    );
    assert_eq!(settings.theme, default.theme);
    assert_eq!(settings.subtitles.color, default.subtitles.color);
    // Each of the two down ten halvings of 1004 values, two reads a step,
    // not a read a value.
    assert!(read <= 1 + 2 * 2 * 10, "{read} reads");
}

#[test]
fn reading_only_some_settings_reads_those_as_a_load_does() {
    let folder = Folder::for_test("settings-only");
    let path = folder.file(FILE).unwrap();
    let text = r#"{
        "command_line_control": true,
        "master_volume": 0.5,
        "screenshots": { "format": "jpeg" }
    }"#;
    files::write_whole(&path, text.as_bytes()).unwrap();
    let only = Settings::load_only(&folder, &["command_line_control", "screenshots"]);
    assert!(only.command_line_control);
    assert_eq!(only.screenshots.format, ScreenshotFormat::Jpeg);
    assert_eq!(
        only.master_volume,
        Settings::default().master_volume,
        "not named"
    );
    assert_eq!(Settings::load_only(&folder, &[]), Settings::default());
}

#[test]
fn reading_only_some_settings_leaves_a_file_it_cant_read_as_it_is() {
    let folder = Folder::for_test("settings-only-bad");
    let path = folder.file(FILE).unwrap();
    let keys = ["command_line_control", "screenshots"];
    // A value it can't take: as Plays starts it out, the rest read.
    let text = r#"{ "command_line_control": "yes", "screenshots": { "format": "jpeg" } }"#;
    files::write_whole(&path, text.as_bytes()).unwrap();
    let only = Settings::load_only(&folder, &keys);
    assert!(!only.command_line_control);
    assert_eq!(only.screenshots.format, ScreenshotFormat::Jpeg);
    for text in [text, r#"{ "command_line_control": true, "the"#, "[true]"] {
        files::write_whole(&path, text.as_bytes()).unwrap();
        let only = Settings::load_only(&folder, &keys);
        assert!(!only.command_line_control, "{text}");
        assert_eq!(fs::read_to_string(&path).unwrap(), text, "left as it is");
        assert_eq!(kept_aside(&path), None, "not kept aside");
    }
    fs::remove_file(&path).unwrap();
    assert_eq!(Settings::load_only(&folder, &keys), Settings::default());
}

/// A window that counts how many times it's drawn.
struct Drawn(std::rc::Rc<std::cell::Cell<usize>>);

impl gpui::Render for Drawn {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        self.0.set(self.0.get() + 1);
        gpui::div()
    }
}

#[gpui::test]
fn a_change_is_told_and_redrawn_one_leaving_them_as_they_were_neither(cx: &mut TestAppContext) {
    use std::cell::Cell;
    use std::rc::Rc;
    let folder = Folder::for_test("settings-unchanged");
    let (drawn, told) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    cx.update(|cx| {
        cx.set_global(folder.clone());
        cx.set_global(Settings::default());
        let told = Rc::clone(&told);
        cx.observe_global::<Settings>(move |_| told.set(told.get() + 1))
            .detach();
    });
    let counting = Rc::clone(&drawn);
    cx.add_window(move |_, _| Drawn(counting));
    cx.run_until_parked();
    let since = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        (drawn.replace(0), told.replace(0))
    };
    since(cx);
    cx.update(|cx| Settings::update(cx, Save::Later, |s| s.subtitles.size += 0.5));
    assert_eq!(since(cx), (1, 1), "a change");
    let size = cx.update(|cx| cx.global::<Settings>().subtitles.size);
    // As a slider moved less than a step.
    cx.update(|cx| Settings::update(cx, Save::Later, |s| s.subtitles.size = size));
    assert_eq!(since(cx), (0, 0), "none");
    // Saved, though, when asked.
    cx.update(|cx| Settings::update(cx, Save::Now, |s| s.subtitles.size = size));
    assert_eq!(since(cx), (0, 0));
    assert_eq!(Settings::load(&folder).subtitles.size, size, "saved");
}
