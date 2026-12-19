use super::*;
use crate::settings::Settings;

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
