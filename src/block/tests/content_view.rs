use super::*;

#[cfg(target_os = "macos")]
#[path = "content_view+macos.rs"]
mod macos;

#[test]
fn video_with_alpha_shows_over_what_settings_say() {
    let mut settings = Settings::default();
    assert_eq!(Under::of(&settings), Under::Checkerboard);
    settings.transparency = Transparency::Color;
    settings.transparency_color = Rgb(0x00b140);
    assert_eq!(Under::of(&settings), Under::Color(Rgb(0x00b140)));
    settings.transparency = Transparency::SeeThrough;
    assert_eq!(Under::of(&settings), Under::Nothing);
}
