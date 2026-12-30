//! Links the static FFmpeg the preview decodes with, and names the library as
//! the extensions look for it.

fn main() {
    ffmpeg_link::link();
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "macos") {
        println!("cargo:rustc-cdylib-link-arg=-Wl,-install_name,@rpath/libPlaysPreview.dylib");
    }
}
