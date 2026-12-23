use super::*;
use crate::settings::Settings;

/// A folder is kept whatever it's called, and with it the other settings.
#[cfg(unix)]
#[test]
fn a_folder_is_saved_and_read_whatever_its_name() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    for name in [&b"/tmp/a b"[..], b"/tmp/shots\xff"] {
        let mut settings = Settings {
            master_volume: 0.25,
            ..Settings::default()
        };
        settings.screenshots.folder = Some(OsStr::from_bytes(name).into());
        let json = settings.to_json().unwrap();
        assert_eq!(Settings::import(&json).unwrap(), settings, "{json}");
    }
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
