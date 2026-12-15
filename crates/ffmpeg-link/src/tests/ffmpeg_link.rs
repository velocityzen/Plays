use super::*;

#[test]
fn ffmpeg_is_built_in_a_folder_named_for_its_version() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let script = fs::read_to_string(root.join("script/build-ffmpeg")).unwrap();
    let version = script
        .lines()
        .find_map(|line| line.strip_prefix("FFMPEG_VERSION="))
        .unwrap();
    let config = fs::read_to_string(root.join(".cargo/config.toml")).unwrap();
    let folder = config
        .lines()
        .find_map(|line| line.strip_prefix("FFMPEG_DIR = { value = \""))
        .and_then(|rest| rest.split('"').next())
        .unwrap();
    assert_eq!(folder, format!("build/ffmpeg-{version}"));
}

#[test]
fn ffmpeg_built_without_a_patch_is_found_out() {
    let patches = std::env::temp_dir().join(format!("ffmpeg-link-patches-{}", std::process::id()));
    fs::create_dir_all(&patches).unwrap();
    for name in ["0001-a.patch", "0002-b.patch", "README"] {
        fs::write(patches.join(name), "").unwrap();
    }
    let unapplied = |listed: &str| unapplied(&patches, listed);
    assert!(unapplied("0001-a.patch\n0002-b.patch\n").is_empty());
    assert_eq!(unapplied("0001-a.patch\n"), ["0002-b.patch"]);
    assert_eq!(unapplied(""), ["0001-a.patch", "0002-b.patch"]);
    assert_eq!(
        unapplied("0001-a.patch.orig\n0002"),
        ["0001-a.patch", "0002-b.patch"]
    );
    fs::remove_dir_all(&patches).unwrap();
    assert!(unapplied("").is_empty(), "no patches, none to apply");
}

#[test]
fn finds_the_patches_script_build_ffmpeg_applies() {
    let found = unapplied(&patches_folder(), "");
    assert!(!found.is_empty());
    let script = fs::read_to_string(patches_folder().join("../build-ffmpeg")).unwrap();
    assert!(script.contains("script/ffmpeg-patches/*.patch"));
}

#[test]
fn leaves_out_pthread_and_on_macos_libraries_linked_already() {
    let arg = |words: &[&str]| {
        words
            .iter()
            .map(|word| word.to_string())
            .collect::<Vec<_>>()
    };
    for apple in [false, true] {
        assert!(!passed(&arg(&["-pthread"]), apple));
        assert!(passed(&arg(&["-ldav1d"]), apple));
        assert!(passed(&arg(&["-framework", "VideoToolbox"]), apple));
    }
    assert!(passed(&arg(&["-lavcodec"]), false));
    assert!(passed(&arg(&["-lm"]), false));
    assert!(!passed(&arg(&["-lavcodec"]), true));
    assert!(!passed(&arg(&["-lm"]), true));
}

#[test]
fn finds_the_runtime_of_a_compiler_named_with_a_wrapper() {
    assert_eq!(runtime_library("env cc"), runtime_library("cc"));
}
