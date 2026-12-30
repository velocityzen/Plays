use std::fs;
use std::path::{Path, PathBuf};

use gpui::TestAppContext;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::*;
use crate::files::{self, Folder};

/// A settings file of a test's own, holding `text`.
pub(super) fn file(name: &str, text: &str) -> PathBuf {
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
    let exported: Value = serde_json::from_str(&Settings::default().to_json().unwrap()).unwrap();
    let nested = [
        ("", fields_read::<Settings>()),
        ("audio_output", fields_read::<AudioOutputSettings>()),
        ("casting", fields_read::<CastingSettings>()),
        ("languages", fields_read::<Languages>()),
        ("music_mode", fields_read::<MusicMode>()),
        ("over_video", fields_read::<OverVideo>()),
        ("playlist_rows", fields_read::<PlaylistRows>()),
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
pub(super) fn kept_aside(path: &Path) -> Option<String> {
    fs::read_to_string(files::with_suffix(path, ".bad")).ok()
}

#[test]
fn the_settings_file_keeps_which_block_has_the_focus_as_block_focus() {
    let settings = Settings {
        block_focus: BlockFocus::Clicked,
        ..Settings::default()
    };
    let json = settings.to_json().unwrap();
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
    let json = settings.to_json().unwrap();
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
    let json = settings.to_json().unwrap();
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
    let json = settings.to_json().unwrap();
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
fn volumes_in_the_file_are_read_within_their_limits() {
    let volumes = |text: &str| {
        let read = Settings::import(text).unwrap();
        (read.default_volume(), read.max_volume())
    };
    let first = Settings::default();
    assert_eq!((first.default_volume(), first.max_volume()), (0.8, 1.0));
    for (text, read) in [
        (
            r#"{ "default_volume": 0.3, "max_volume": 0.6 }"#,
            (0.3, 0.6),
        ),
        (
            r#"{ "default_volume": 1.5, "max_volume": 1.75 }"#,
            (1.5, 1.75),
        ),
        // A new file is no louder than the maximum.
        (
            r#"{ "default_volume": 0.9, "max_volume": 0.6 }"#,
            (0.6, 0.6),
        ),
        (r#"{ "default_volume": 1.5 }"#, (1.0, 1.0)),
        // Out of all limits.
        (
            r#"{ "default_volume": 3.0, "max_volume": 5.0 }"#,
            (2.0, 2.0),
        ),
        (
            r#"{ "default_volume": -0.5, "max_volume": -2.0 }"#,
            (0.0, 0.1),
        ),
    ] {
        assert_eq!(volumes(text), read, "{text}");
        assert_eq!(
            {
                let loaded = Settings::load_from(&file("volumes", text));
                (loaded.default_volume(), loaded.max_volume())
            },
            read,
            "{text}"
        );
    }
}

#[test]
fn missing_fields_fall_back_to_defaults() {
    let settings: Settings =
        serde_json::from_str(r#"{ "max_volume": 0.5, "theme": "light" }"#).unwrap();
    assert_eq!(settings.max_volume, 0.5);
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
    let path = file("old-fit", r#"{ "max_volume": 0.5, "video_fit": "cover" }"#);
    let settings = Settings::load_from(&path);
    assert_eq!(
        (settings.max_volume, settings.video_fit),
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
        r#"{ "max_volume": 0.5, "upscaling": "bicubic" }"#,
    );
    let settings = Settings::load_from(&path);
    assert_eq!(
        (settings.max_volume, settings.upscaling),
        (0.5, Upscaling::Smooth)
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
                ..filters::Filters::default()
            }
        );
    }
    // Ways Plays has none of: only those settings are lost, back to off.
    assert_eq!(Deblocking::from_key("medium"), None);
    let path = file(
        "unknown-deblocking",
        r#"{ "max_volume": 0.5, "deinterlace": "yadif", "deblocking": "medium" }"#,
    );
    let settings = Settings::load_from(&path);
    assert_eq!(
        (
            settings.max_volume,
            settings.deinterlace,
            settings.deblocking
        ),
        (0.5, false, Deblocking::Off)
    );
}

#[test]
fn debanding_starts_off_and_is_kept_as_the_commands_say_it() {
    assert_eq!(Settings::default().debanding, Debanding::Off);
    for (debanding, key) in Debanding::ALL.into_iter().zip(["off", "light", "strong"]) {
        let settings = Settings {
            debanding,
            ..Settings::default()
        };
        assert_eq!(settings.filters().deband, debanding.filtered());
        let written = serde_json::to_value(settings).unwrap();
        assert_eq!((&written["debanding"], debanding.key()), (&key.into(), key));
        assert_eq!(Debanding::from_key(key), Some(debanding));
        assert_eq!(Debanding::of(debanding.filtered()), debanding);
        let text = format!(r#"{{ "debanding": "{key}" }}"#);
        let read = serde_json::from_str::<Settings>(&text).unwrap();
        assert_eq!(read.debanding, debanding);
    }
    // A way Plays has none of: only that setting is lost, back to off.
    assert_eq!(Debanding::from_key("medium"), None);
    let path = file(
        "unknown-debanding",
        r#"{ "deblocking": "light", "debanding": "medium" }"#,
    );
    let settings = Settings::load_from(&path);
    assert_eq!(
        (settings.deblocking, settings.debanding),
        (Deblocking::Light, Debanding::Off)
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
        r#"{ "max_volume": 0.5, "icon_color": "teal" }"#,
    );
    let settings = Settings::load_from(&path);
    assert_eq!(
        (settings.max_volume, settings.icon_color),
        (0.5, IconColor::Pink)
    );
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
