use std::fs;

use gpui::TestAppContext;

use super::*;
use crate::settings::tests::{file, kept_aside};
use crate::settings::{Save, ScreenshotFormat, ThemeMode};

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
    let json = settings.to_json().unwrap();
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
fn exported_settings_import_as_they_were() {
    let settings = Settings {
        master_volume: 0.25,
        theme: ThemeMode::Dark,
        ..Settings::default()
    };
    let imported = Settings::import(&settings.to_json().unwrap()).unwrap();
    assert_eq!(imported, settings);
}

#[test]
fn imports_take_the_defaults_for_what_they_leave_out() {
    let imported = Settings::import(r#"{ "master_volume": 0.5 }"#).unwrap();
    assert_eq!(imported.master_volume, 0.5);
    assert_eq!(imported.theme, Settings::default().theme);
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
    let path = file("whole", &saved.to_json().unwrap());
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
