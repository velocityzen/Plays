use std::fs;
use std::path::PathBuf;

use serde_json::json;

use crate::cli::Unanswered;
use crate::cli::tests::{Ran, command_line};
use crate::files::Folder;

/// A folder of its own for the test `name`, with a file for each of `files`.
fn folder(name: &str, files: &[(&str, &[u8])]) -> PathBuf {
    let folder = Folder::for_test(name).file("in").unwrap();
    fs::create_dir_all(&folder).unwrap();
    for (name, contents) in files {
        fs::write(folder.join(name), contents).unwrap();
    }
    folder
}

/// What `plays preset` does with `args`, with no Plays to ask.
fn run(args: &[&str]) -> Ran {
    command_line(None, Unanswered::Fails, &[&["preset"], args].concat())
}

const BASS: &[u8] = b"Preamp: -6 dB\nFilter 1: ON PK Fc 31 Hz Gain 6.5 dB Q 1.41\n\
    Filter 2: ON PK Fc 16000 Hz Gain -12 dB Q 1.41\n";
const BASS_GAINS: [f64; 10] = [6.5, 0., 0., 0., 0., 0., 0., 0., 0., -12.];

#[test]
fn a_preset_is_read_here_without_plays_as_text_or_as_json() {
    let folder = folder("cli-preset", &[("My Bass.txt", BASS)]);
    let file = folder.join("My Bass.txt");
    let path = file.to_str().unwrap();

    let text = run(&[path]);
    assert_eq!((text.status, text.err.as_str()), (0, ""), "{text:?}");
    let lines: Vec<&str> = text.out.lines().collect();
    assert_eq!(lines.len(), 11, "{lines:#?}");
    assert_eq!(lines[0], path);
    assert_eq!(lines[1], " 31 Hz   +6.5 dB");
    assert_eq!(lines[3], "125 Hz      0 dB");
    assert_eq!(lines[10], "16 kHz    −12 dB");

    let value = json!({"name": "My Bass", "bands": BASS_GAINS});
    let one = run(&["--json", path]);
    assert_eq!((one.status, one.err.as_str()), (0, ""), "{one:?}");
    assert_eq!(one.json(), value, "an object for one");
    let two = run(&[path, path, "--json"]);
    assert_eq!(two.json(), json!([value, value]), "a list for more");
    let twice = run(&[path, path]);
    assert_eq!(twice.out, format!("{0}\n{0}", text.out), "a line between");

    // The file is all there is, as it was.
    assert_eq!(fs::read(&file).unwrap(), BASS);
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
}

/// A name that a preset of Plays has is no other name here, where none is
/// added.
#[test]
fn files_of_other_programs_are_read_too() {
    let mut winamp = b"Winamp EQ library file v1.1\x1a!--Entry1".to_vec();
    winamp.resize(31 + 257, 0);
    winamp.extend([31; 11]);
    let foobar2000 = "0\r\n".repeat(18);
    let easy_effects = br#"{"output": {"equalizer#0": {"left": {"band0":
        {"type": "Bell", "mode": "APO (DR)", "frequency": 1000, "gain": 3.3, "q": 1.41}}}}}"#;
    let folder = folder(
        "cli-preset-others",
        &[
            ("Rock.eqf", &winamp),
            ("Flat.feq", foobar2000.as_bytes()),
            ("Voice.json", easy_effects),
        ],
    );
    let paths = ["Rock.eqf", "Flat.feq", "Voice.json"].map(|name| folder.join(name));
    let mut args = vec!["--json"];
    args.extend(paths.iter().map(|path| path.to_str().unwrap()));
    let flat = [0.0; 10];
    let mut voice = flat;
    voice[5] = 3.3;
    assert_eq!(
        run(&args).json(),
        json!([
            {"name": "Rock", "bands": flat},
            {"name": "Flat", "bands": flat},
            {"name": "Voice", "bands": voice},
        ])
    );
}

#[test]
fn what_has_no_preset_is_said_and_the_rest_printed() {
    let folder = folder(
        "cli-preset-odd",
        &[("notes.txt", b"Buy milk"), ("Bass.txt", BASS)],
    );
    let path = |name: &str| folder.join(name).to_str().unwrap().to_owned();
    let (notes, bass, gone) = (path("notes.txt"), path("Bass.txt"), path("gone.eqf"));
    let nothing = format!("plays: could not read {notes}: it has no filters of an equalizer");
    let missing = format!("plays: could not read {gone}: No such file or directory (os error 2)");

    let listed = run(&["--json", &notes, &bass, &gone]);
    assert_eq!(listed.failed(), (1, &*format!("{nothing}\n{missing}")));
    assert_eq!(
        listed.json(),
        json!([{"name": "Bass", "bands": BASS_GAINS}]),
        "a list, as more were asked for"
    );
    let text = run(&[&notes, &bass]);
    assert_eq!(text.failed(), (1, &*nothing));
    assert_eq!(text.out, run(&[&bass]).out);

    for args in [&["--json", &notes][..], &[&notes]] {
        let none = run(args);
        assert_eq!((none.failed(), none.out.as_str()), ((1, &*nothing), ""));
    }
    let directory = folder.to_str().unwrap();
    let why = format!("plays: could not read {directory}: it's not a file");
    assert_eq!(run(&[directory]).failed(), (1, &*why));
    assert_eq!(run(&[]).status, 2, "no file to read");
}
