use serde_json::json;

use super::*;

#[test]
fn a_commands_paths_go_in_full_and_the_rest_as_given() {
    let here = std::env::current_dir().unwrap();
    let full = |path: &str| here.join(path).display().to_string();
    let home = dirs::home_dir()
        .unwrap()
        .join("Movies")
        .display()
        .to_string();
    let args = json!({
        "urls": ["clip.mkv", "~/Movies", "/media/a.mkv", "https://example.com/live.m3u8",
            "file:///media/b.mkv", 2],
        "kind": "video.mkv",
    });
    assert_eq!(
        full_paths("app.open", args),
        json!({
            "urls": [full("clip.mkv"), home, "/media/a.mkv", "https://example.com/live.m3u8",
                "file:///media/b.mkv", 2],
            "kind": "video.mkv",
        }),
        "only urls is paths"
    );
    let args = json!({"path": "a.mkv"});
    assert_eq!(
        full_paths("block.playback.play_file", args),
        json!({"path": full("a.mkv")})
    );

    for (command, args) in [
        ("window.rename", json!({"label": "a.mkv"})),
        ("app.open", json!(null)),
        ("app.open", json!({})),
        ("playback.nope", json!({"path": "a.mkv"})),
    ] {
        assert_eq!(full_paths(command, args.clone()), args, "{command} {args}");
    }
}
