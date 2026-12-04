use super::*;

#[test]
fn the_command_reference_is_current() {
    let kept = include_str!("../../docs/commands.md");
    assert!(
        reference::reference() == kept,
        "docs/commands.md isn't as the commands are: \
         cargo run -- actions --markdown > docs/commands.md"
    );
    let ran = command_line(None, Unanswered::Fails, &["actions", "--markdown"]);
    assert_eq!(ran.out, reference::reference());
    #[cfg(debug_assertions)]
    assert!(
        api::find("app.show_components").is_some() && !kept.contains("app.show_components"),
        "but not the commands for working on Plays, which release builds don't have"
    );
    let play = "#### Play/Pause\n\n`block.playback.play_pause`: ";
    assert!(kept.contains(play), "each command under its title");
    assert!(kept.contains("- Keys: Space, P\n"));
    assert!(kept.contains("- Keys: ⌃⌘F, \\\\\n"), "\\ escaped");
    assert!(
        kept.contains("  - `time` (a number, at least 0): "),
        "arguments"
    );
}
