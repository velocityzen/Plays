//! The scripts that complete the command line: what clap is told each
//! word can be, and what bash, fish and Nushell offer with the scripts
//! loaded, as a terminal or an editor would ask them; zsh's is read for
//! mistakes. How names are quoted for each shell is crate `completions`'
//! to test.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command as Process, Output};

use super::*;
use crate::cast::Protocol;

/// A folder of a test's own, with the script for a shell in it: removed
/// once the test is done with it, whether it passed or not.
struct Scratch {
    folder: PathBuf,
    script: PathBuf,
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

/// A folder of the test's own, named for it, with the script for `shell`
/// in it, as `plays`.
fn with_script(name: &str, shell: Shell) -> Scratch {
    let folder = std::env::temp_dir()
        .join("plays-tests")
        .join(format!("completions-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    let mut script = Vec::new();
    completions(&mut script, shell).unwrap();
    let path = folder.join("plays");
    fs::write(&path, script).unwrap();
    Scratch {
        folder,
        script: path,
    }
}

#[test]
fn a_tests_folder_goes_once_it_is_done_with() {
    let scratch = with_script("gone", Shell::Bash);
    let folder = scratch.folder.clone();
    assert!(scratch.script.is_file());
    drop(scratch);
    assert!(!folder.exists());
}

/// Each line `output` printed, having printed nothing on stderr.
fn printed(output: &Output) -> Vec<String> {
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_owned)
        .collect()
}

/// The names `command` offers for the word `arg` of its subcommand at
/// `path`, each with what it is.
fn offered(command: &Command, path: &[&str], arg: &str) -> Vec<(String, String)> {
    let mut command = command;
    for name in path {
        command = command.find_subcommand(name).unwrap();
    }
    let arg = command
        .get_arguments()
        .find(|found| found.get_id() == arg)
        .unwrap_or_else(|| panic!("{path:?} has no {arg}"));
    arg.get_possible_values()
        .iter()
        .map(|value| {
            let help = value.get_help().map(ToString::to_string);
            (value.get_name().to_owned(), help.unwrap_or_default())
        })
        .collect()
}

fn names(offered: &[(String, String)]) -> Vec<&str> {
    offered.iter().map(|(name, _)| name.as_str()).collect()
}

#[test]
fn the_words_that_name_commands_or_settings_are_told_the_names() {
    let command = command();
    let commands: Vec<(String, String)> = api::all()
        .map(|spec| (spec.id.to_owned(), spec.title.to_owned()))
        .collect();
    for path in [&["do"][..], &["api", "describe"], &["api", "call"]] {
        assert_eq!(offered(&command, path, "command"), commands, "{path:?}");
    }
    let namespaces = api::commands::NAMESPACES
        .iter()
        .map(|&(id, title)| (id.to_owned(), title.to_owned()));
    assert_eq!(
        offered(&command, &["actions"], "search"),
        namespaces
            .chain(commands.iter().cloned())
            .collect::<Vec<_>>(),
        "a namespace or a command to look for"
    );
    assert!(offered(&command, &["do"], "args").is_empty());
    assert!(offered(&command, &["api", "call"], "args").is_empty());

    let keys = offered(&command, &["settings", "get"], "key");
    assert_eq!(keys, offered(&command, &["settings", "set"], "key"));
    assert!(offered(&command, &["settings", "set"], "value").is_empty());
    let size = fields::find("subtitles.size", &[]).unwrap();
    assert!(
        keys.contains(&("subtitles.size".to_owned(), size.title.into_owned())),
        "{keys:?}"
    );
    for kind in [Protocol::Chromecast, Protocol::Dlna, Protocol::AirPlay] {
        assert!(
            names(&keys).contains(&fields::look_with(kind).as_str()),
            "{kind}"
        );
    }
}

/// Whether there's a bash to ask what it offers, one that completes: one
/// built without readline, as Nix's own, has no `complete`. Why not is
/// said.
fn bash_completes() -> bool {
    let has = ["--norc", "--noprofile", "-c", "type -t complete || true"];
    let why = match Process::new("bash").args(has).output() {
        Ok(output) if printed(&output) == ["builtin"] => return true,
        Ok(_) => "the bash here has no `complete`, built without programmable completion",
        Err(err) if err.kind() == io::ErrorKind::NotFound => "no bash to ask what it offers",
        Err(err) => panic!("{err}"),
    };
    test_skipped::skip(test_skipped::Need::Shell, why);
    false
}

/// What bash offers for the last of `words`, with `script` loaded.
fn bash_offers(script: &Path, words: &[&str]) -> Vec<String> {
    const ASK: &str = r#"source "$1"; shift
COMP_WORDS=("$@"); COMP_CWORD=$(($# - 1)); COMP_LINE="$*"; COMP_POINT=${#COMP_LINE}
_plays plays "${COMP_WORDS[COMP_CWORD]}" "${COMP_WORDS[COMP_CWORD-1]}"
printf '%s\n' "${COMPREPLY[@]}""#;
    let output = Process::new("bash")
        .args(["--norc", "--noprofile", "-c", ASK, "bash"])
        .arg(script)
        .args(words)
        .output()
        .unwrap();
    printed(&output)
}

/// Beside the script in `scratch`: a Lua script, a folder with one in it,
/// and a film.
fn scripts_beside(scratch: &Scratch) {
    let folder = &scratch.folder;
    fs::create_dir(folder.join("scripts")).unwrap();
    for file in [
        "seek.lua",
        "scripts/next.lua",
        "film.mkv",
        "scripts/film.mkv",
    ] {
        fs::write(folder.join(file), b"").unwrap();
    }
}

#[test]
fn bash_completes_subcommands_commands_ids_setting_keys_and_shells() {
    if !bash_completes() {
        return;
    }
    let scratch = with_script("bash", Shell::Bash);
    let offers = |words: &[&str]| bash_offers(&scratch.script, words);
    assert_eq!(offers(&["plays", "wi"]), ["window"]);
    // Lua scripts, and folders to find them in.
    scripts_beside(&scratch);
    let folder = scratch.folder.to_str().unwrap();
    let mut scripts = offers(&["plays", "do", &format!("{folder}/s")]);
    scripts.sort();
    let script = |name: &str| format!("{folder}/{name}");
    assert_eq!(scripts, [script("scripts"), script("seek.lua")]);
    assert_eq!(
        offers(&["plays", "do", &format!("{folder}/scripts/")]),
        [script("scripts/next.lua")]
    );
    let seeks = offers(&["plays", "do", "block.playback.seek"]);
    assert!(
        seeks.contains(&"block.playback.seek_forward".to_owned()),
        "{seeks:?}"
    );
    assert!(seeks.iter().all(|id| id.starts_with("block.playback.seek")));
    assert_eq!(
        offers(&["plays", "-w", "1", "do", "block.playback.seek"]),
        seeks
    );
    assert_eq!(
        offers(&["plays", "api", "describe", "app.qu"]),
        ["app.quit"]
    );
    assert_eq!(offers(&["plays", "api", "call", "app.qu"]), ["app.quit"]);
    let video = offers(&["plays", "actions", "block.vid"]);
    assert!(
        video.contains(&"block.video".to_owned())
            && video.contains(&"block.video.flip_vertically".to_owned()),
        "{video:?}"
    );
    assert_eq!(
        offers(&["plays", "settings", "get", "subtitles.si"]),
        ["subtitles.size"]
    );
    assert_eq!(
        offers(&["plays", "settings", "set", "casting.look_with."]).len(),
        4
    );
    assert_eq!(offers(&["plays", "completions", "f"]), ["fish"]);
}

/// What fish prints for `args`, in `folder`, or nothing if there's no fish
/// to ask.
fn fish(folder: &Path, args: &[&str]) -> Option<Vec<String>> {
    match Process::new("fish")
        .arg("--no-config")
        .args(args)
        .current_dir(folder)
        .output()
    {
        Ok(output) => Some(printed(&output)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            test_skipped::skip(test_skipped::Need::Shell, "no fish to ask what it offers");
            None
        }
        Err(err) => panic!("{err}"),
    }
}

#[test]
fn fish_completes_commands_ids_setting_keys_and_shells_and_still_files() {
    let scratch = with_script("fish", Shell::Fish);
    fs::write(scratch.folder.join("film.mkv"), b"").unwrap();
    let script = scratch.script.to_str().unwrap();
    let offers = |line: &str| {
        fish(
            &scratch.folder,
            &["-c", "source $argv[1]; complete -C $argv[2]", script, line],
        )
    };
    let Some(seeks) = offers("plays do block.playback.seek") else {
        return;
    };
    assert!(
        seeks.contains(&"block.playback.seek\tSeek To".to_owned()),
        "{seeks:?}"
    );
    assert!(seeks.iter().all(|id| id.starts_with("block.playback.seek")));
    assert_eq!(offers("plays -w 1 do block.playback.seek"), Some(seeks));
    let given = offers("plays do block.playback.seek ").unwrap();
    assert!(!given.iter().any(|id| id.contains('\t')), "{given:?}");

    let quit = Some(vec!["app.quit\tQuit Plays".to_owned()]);
    assert_eq!(offers("plays api describe app.qu"), quit);
    assert_eq!(offers("plays api call app.qu"), quit);
    let listed = offers("plays api list ").unwrap();
    assert!(
        !listed.iter().any(|id| id.starts_with("app.")),
        "{listed:?}"
    );

    let keys = offers("plays settings get subtitles.si").unwrap();
    assert_eq!(keys.len(), 1, "{keys:?}");
    assert!(keys[0].starts_with("subtitles.size\t"), "{keys:?}");
    assert_eq!(
        offers("plays settings set casting.look_with.")
            .unwrap()
            .len(),
        4
    );

    let mut shells = offers("plays completions ").unwrap();
    shells.sort();
    assert_eq!(shells, ["bash", "fish", "lua", "nushell", "zsh"]);
    assert_eq!(offers("plays open fi"), Some(vec!["film.mkv".to_owned()]));

    // Lua scripts, and folders to find them in; then nor them nor ids.
    scripts_beside(&scratch);
    let scripts = |line| offers(line).unwrap();
    assert_eq!(scripts("plays do scri"), ["scripts/"]);
    assert_eq!(scripts("plays do see"), ["seek.lua"]);
    assert_eq!(scripts("plays do scripts/"), ["scripts/next.lua"]);
    let all = scripts("plays do ");
    assert!(all.contains(&"seek.lua".to_owned()), "{all:?}");
    assert!(!all.contains(&"film.mkv".to_owned()), "{all:?}");
    let given = scripts("plays do seek.lua ");
    assert!(!given.iter().any(|id| id.contains('\t')), "{given:?}");
}

#[test]
fn nushell_offers_the_commands_ids_and_setting_keys_each_with_what_it_is() {
    let scratch = with_script("nushell", Shell::Nushell);
    let text = fs::read_to_string(&scratch.script).unwrap();
    assert!(text.starts_with("module completions {"), "{text}");
    assert!(text.ends_with("export use completions *\n"));
    // What the completer called `name` offers, from its opening brace to
    // its closing one.
    let offers = |name: &str| -> &str {
        let head = format!("def \"nu-complete {name}\" [");
        let at = text.find(&head).unwrap_or_else(|| panic!("no {name}"));
        let at = at + text[at..].find('{').unwrap() + 1;
        &text[at..at + text[at..].find("\n  }").unwrap()]
    };
    let seek = r#"{ value: "block.playback.seek", description: "Seek To" }"#;
    for path in ["plays do", "plays api describe", "plays api call"] {
        let typed = format!(r#": string@"nu-complete {path} command""#);
        assert!(text.contains(&typed), "{path}");
        let names = offers(&format!("{path} command"));
        assert!(names.contains(seek), "{names}");
        assert_eq!(
            names.matches("{ value: \"").count(),
            api::all().count(),
            "{path}: each command, with what it is"
        );
        assert_eq!(
            names.contains("str ends-with \".lua\""),
            path == "plays do",
            "{path}: Lua scripts too"
        );
    }
    let size = fields::find("subtitles.size", &[]).unwrap();
    let size = format!(
        r#"{{ value: "subtitles.size", description: "{}" }}"#,
        size.title
    );
    for path in ["plays settings get", "plays settings set"] {
        let keys = offers(&format!("{path} key"));
        assert!(keys.contains(&size), "{keys}");
    }
    let shells = offers("plays completions shell");
    for shell in ["bash", "zsh", "fish", "nushell", "lua"] {
        assert!(shells.contains(&format!("\"{shell}\"")), "{shells}");
    }
    assert!(text.contains("export extern \"plays open\" ["));
    assert!(!text.contains("complete -c plays"), "fish's lines");
}

/// What Nushell prints for `args`, in `folder`, with no config of its
/// own, or nothing if there's no Nushell to ask.
fn nu(folder: &Path, args: &[&str]) -> Option<Vec<String>> {
    match Process::new("nu")
        .arg("--no-config-file")
        .args(args)
        .current_dir(folder)
        .output()
    {
        Ok(output) => Some(printed(&output)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            test_skipped::skip(test_skipped::Need::Shell, "no nu to ask what it offers");
            None
        }
        Err(err) => panic!("{err}"),
    }
}

/// What Nushell offers for the end of `line`, in `folder`, with the
/// script there as `plays.nu` and used, as `use plays.nu *` in its config
/// would; as an editor asks it.
fn nu_offers(folder: &Path, line: &str) -> Option<Vec<String>> {
    let typed = format!("use plays.nu *\n{line}");
    fs::write(folder.join("typed.nu"), &typed).unwrap();
    let at = typed.len().to_string();
    let printed = nu(folder, &["--ide-complete", &at, "typed.nu"])?;
    let listed: serde_json::Value = serde_json::from_str(&printed.concat()).unwrap();
    let offered = listed["completions"].as_array().unwrap().iter();
    Some(
        offered
            .map(|name| name.as_str().unwrap().to_owned())
            .collect(),
    )
}

#[test]
fn nushell_completes_commands_ids_setting_keys_shells_and_files() {
    let scratch = with_script("nushell-asked", Shell::Nushell);
    fs::copy(&scratch.script, scratch.folder.join("plays.nu")).unwrap();
    fs::write(scratch.folder.join("film.mkv"), b"").unwrap();
    let offers = |line: &str| nu_offers(&scratch.folder, line);
    let Some(seeks) = offers("plays do block.playback.seek") else {
        return;
    };
    assert!(
        seeks.contains(&"block.playback.seek_forward".to_owned()),
        "{seeks:?}"
    );
    assert!(seeks.iter().all(|id| id.starts_with("block.playback.seek")));
    // An option before the subcommand hides it from Nushell; after, not.
    assert_eq!(offers("plays do -w 1 block.playback.seek"), Some(seeks));
    let quit = Some(vec!["app.quit".to_owned()]);
    assert_eq!(offers("plays api describe app.qu"), quit);
    assert_eq!(offers("plays api call app.qu"), quit);
    assert_eq!(
        offers("plays settings get subtitles.si"),
        Some(vec!["subtitles.size".to_owned()])
    );
    assert_eq!(
        offers("plays settings set casting.look_with.")
            .unwrap()
            .len(),
        4
    );
    assert_eq!(
        offers("plays completions n"),
        Some(vec!["nushell".to_owned()])
    );
    assert_eq!(offers("plays open fi"), Some(vec!["film.mkv".to_owned()]));

    // Lua scripts, and folders to find them in.
    scripts_beside(&scratch);
    let scripts = |line| offers(line).unwrap();
    assert_eq!(scripts("plays do scri"), ["scripts/"]);
    assert_eq!(scripts("plays do see"), ["seek.lua"]);
    assert_eq!(scripts("plays do scripts/"), ["scripts/next.lua"]);
    let all = scripts("plays do ");
    assert!(all.contains(&"seek.lua".to_owned()), "{all:?}");
    assert!(!all.contains(&"film.mkv".to_owned()), "{all:?}");
}

#[test]
fn zsh_reads_its_script_and_it_offers_the_commands_ids_and_files() {
    let scratch = with_script("zsh", Shell::Zsh);
    let script = &scratch.script;
    match Process::new("zsh")
        .args(["--no-rcs", "-n"])
        .arg(script)
        .output()
    {
        Ok(output) => {
            printed(&output);
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            test_skipped::skip(test_skipped::Need::Shell, "no zsh to read it");
        }
        Err(err) => panic!("{err}"),
    }
    let text = fs::read_to_string(script).unwrap();
    assert!(text.starts_with("#compdef plays"));
    // What each such word offers, from its name to the end of its names.
    let offers = |word: &str| -> Vec<&str> {
        text.match_indices(word)
            .map(|(at, _)| {
                let rest = &text[at..];
                &rest[..rest.find("))'").unwrap_or_default()]
            })
            .collect()
    };
    let commands = [offers("':command"), offers("'names:command:")].concat();
    assert_eq!(commands.len(), 3, "do, api describe and api call");
    for names in commands {
        assert!(
            names.contains(r#"block.playback.seek\:"Seek To""#),
            "{names}"
        );
    }
    let keys = offers("':key:");
    assert_eq!(keys.len(), 2, "settings get and set");
    for names in keys {
        assert!(names.contains(r"subtitles.size\:"), "{names}");
    }
    assert!(
        text.contains(":_plays__subcmd__do__command' \\\n"),
        "do's word offers both"
    );
    assert!(text.contains(r#"'files:file:_files -g "*.lua"'"#));
    assert!(text.contains("':shell:(bash zsh fish nushell lua)'"));
    assert!(text.contains("'*::paths:_files'"));
    assert!(!text.contains("complete -c plays"), "fish's lines");
}

#[test]
fn for_lua_it_prints_the_definitions_of_a_scripts_plays() {
    let mut printed = Vec::new();
    completions(&mut printed, Shell::Lua).unwrap();
    assert_eq!(String::from_utf8(printed).unwrap(), lua::definitions());
}
