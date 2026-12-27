//! zsh's script, read for mistakes where zsh is installed, as text.

use std::fs;

use clap::{Arg, Command};

use crate::tests::{SCRIPTS, ask, with_script};
use crate::{Shell, script};

#[test]
fn zsh_offers_the_files_a_word_takes_besides_its_names() {
    let scratch = with_script("zsh-files", Shell::Zsh, "_my-probe", &[SCRIPTS]);
    let text = fs::read_to_string(&scratch.script).unwrap();
    if ask("zsh", &scratch.folder, &["--no-rcs", "-n", "_my-probe"]).is_none() {
        return;
    }
    assert!(
        text.contains("':word:_my-probe__subcmd__play__word' \\\n"),
        "{text}"
    );
    let function = "(( $+functions[_my-probe__subcmd__play__word] )) ||
_my-probe__subcmd__play__word() {
    _alternative \\
        'names:word:((one\\:\"The first\"";
    assert!(text.contains(function), "{text}");
    assert!(
        text.contains(
            "'files:file:_files -g \"*.lua\"'\n}\n\nif [ \"$funcstack[1]\" = \"_my-probe\" ]"
        ),
        "{text}"
    );
}

/// Files are offered besides names that say nothing too, whatever their
/// word says.
#[test]
fn zsh_offers_files_besides_names_that_say_nothing() {
    let word = |says: &'static str| {
        Arg::new("word")
            .help(says)
            .required(true)
            .value_parser(["one", "two"])
    };
    for says in ["", "A word:(one of two)"] {
        let mut command = Command::new("my-probe").subcommand(Command::new("play").arg(word(says)));
        let text = script(Shell::Zsh, &mut command, "my-probe", &[SCRIPTS]);
        assert!(
            text.contains(":_my-probe__subcmd__play__word' \\\n"),
            "{text}"
        );
        assert!(
            text.contains(
                "    _alternative \\
        'names:word:(one two)' \\
        'files:file:_files -g \"*.lua\"'\n}"
            ),
            "{text}"
        );
        let folder = std::env::temp_dir();
        ask("zsh", &folder, &["--no-rcs", "-n", "-c", &text]);
    }
}
