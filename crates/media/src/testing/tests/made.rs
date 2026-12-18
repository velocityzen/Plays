use super::*;

/// Without the tool that makes their media, the tests fail rather than
/// pass having checked nothing.
#[test]
#[should_panic(expected = "isn't installed")]
fn media_that_cant_be_made_fails_the_test() {
    made_by("plays-no-such-tool", "never-made.mp4", &[]);
}

/// So do media the tool fails to make, as one without an encoder would.
#[test]
#[should_panic(expected = "couldn't make never-made.mkv")]
fn media_the_tool_fails_to_make_fails_the_test() {
    made_by("false", "never-made.mkv", &[]);
}

/// What makes `text`, as `made_in` asks.
fn writing(text: &'static str) -> impl FnOnce(&Path) -> Result<(), String> {
    move |out| fs::write(out, text).map_err(|err| err.to_string())
}

/// What's made goes where tests look only once it's whole, and a test
/// wanting it as it's made waits for it, rather than make it too.
#[test]
fn made_once_and_whole_as_others_wait() {
    use std::sync::mpsc;
    let folder = &crate::testing::test_folder("made-once");
    let path = folder.join("clip.txt");
    let (halfway, at_halfway) = mpsc::channel();
    let (go_on, going_on) = mpsc::channel();
    std::thread::scope(|scope| {
        let first = scope.spawn(move || {
            made_in(folder, "clip.txt", "whole", move |out| {
                fs::write(out, "half").unwrap();
                halfway.send(()).unwrap();
                going_on.recv().unwrap();
                fs::write(out, "whole").map_err(|err| err.to_string())
            })
        });
        at_halfway.recv().unwrap();
        let half_made_seen = path.exists();
        let second =
            scope.spawn(|| made_in(folder, "clip.txt", "whole", |_| Err("made twice".into())));
        crate::testing::until(|| WAITED.lock().unwrap().contains(&path));
        go_on.send(()).unwrap();
        for made in [first, second] {
            assert_eq!(fs::read_to_string(made.join().unwrap()).unwrap(), "whole");
        }
        assert!(!half_made_seen, "half made where tests look");
    });
}

/// Made another way, or not said how, as a run cut short before left it,
/// it's made again, and so is one gone since; made the same way, it isn't.
#[test]
fn made_another_way_its_made_again() {
    let folder = crate::testing::test_folder("made-again");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("clip.txt"), "cut short").unwrap();
    let path = made_in(&folder, "clip.txt", "the first way", writing("first"));
    assert_eq!(fs::read_to_string(&path).unwrap(), "first");
    made_in(&folder, "clip.txt", "another", writing("another"));
    assert_eq!(fs::read_to_string(&path).unwrap(), "another");
    fs::remove_file(&path).unwrap();
    made_in(&folder, "clip.txt", "another", writing("again"));
    assert_eq!(fs::read_to_string(&path).unwrap(), "again");
    made_in(&folder, "clip.txt", "another", |_| Err("made again".into()));
}

/// Made by another version of its program, as after an upgrade, it's
/// made again; by the same, it isn't. A program that can't be run has no
/// version.
#[test]
fn made_by_another_version_of_its_program_its_made_again() {
    let folder = crate::testing::test_folder("made-by-a-version");
    let args = ["-f", "lavfi", "-i", "color=size=16x16", "-frames:v", "1"];
    let none: &[(&str, &str)] = &[];
    let how = recipe("ffmpeg", none, &args);
    let making = running("ffmpeg", "frame.png", none, &args);
    let path = made_in(&folder, "frame.png", &how, making);
    let said = Command::new("ffmpeg").arg("-version").output().unwrap();
    let said = String::from_utf8_lossy(&said.stdout);
    let line = said.lines().next().unwrap_or_default();
    assert!(line.starts_with("ffmpeg version"), "{said}");
    let made = path.with_added_extension("made");
    assert_eq!(fs::read_to_string(&made).unwrap(), how);
    assert!(how.contains(line), "{how} says nothing of {line}");
    let again = |_: &Path| Err("made again by the same version".into());
    made_in(&folder, "frame.png", &how, again);
    fs::write(&made, how.replace(line, "ffmpeg version 0.1")).unwrap();
    made_in(&folder, "frame.png", &how, writing("again"));
    assert_eq!(fs::read_to_string(&path).unwrap(), "again", "made again");
    assert_eq!(version("plays-no-such-tool"), "");
}

/// One cut short is never kept: none is where tests look, nor where it
/// was made, and the next test makes it again.
#[test]
fn one_cut_short_is_never_kept() {
    let folder = crate::testing::test_folder("cut-short");
    let cut = std::panic::catch_unwind(|| {
        made_in(&folder, "clip.txt", "whole", |out| {
            fs::write(out, "half").unwrap();
            Err("cut short".into())
        })
    });
    assert!(cut.is_err());
    assert!(!folder.join("clip.txt").exists());
    assert_eq!(fs::read_dir(folder.join(".making")).unwrap().count(), 0);
    let path = made_in(&folder, "clip.txt", "whole", writing("whole"));
    assert_eq!(fs::read_to_string(path).unwrap(), "whole");
}

/// A folder made another way takes the place of the last, all of it.
#[test]
fn a_folder_made_another_way_takes_the_place_of_the_last() {
    let folder = crate::testing::test_folder("folder-again");
    let holding = |file: &'static str| {
        move |out: &Path| {
            fs::create_dir(out)
                .and_then(|()| fs::write(out.join(file), ""))
                .map_err(|err| err.to_string())
        }
    };
    made_in(&folder, "hls", "one", holding("one.ts"));
    let path = made_in(&folder, "hls", "two", holding("two.ts"));
    let held: Vec<_> = fs::read_dir(path)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(held, ["two.ts"]);
}

/// Inputs are written for it alone, where it's made, and are part of how
/// it's made: others make it again.
#[test]
fn its_inputs_are_its_own_and_others_make_it_again() {
    let folder = crate::testing::test_folder("made-from");
    let subtitles = |text: &str| {
        let srt = format!("1\n00:00:01,000 --> 00:00:02,000\n{text}\n");
        let inputs = [("in.srt", srt.as_str())];
        let args = ["-i", "in.srt"];
        let path = made_in(
            &folder,
            "out.srt",
            &recipe("ffmpeg", &inputs, &args),
            running("ffmpeg", "out.srt", &inputs, &args),
        );
        fs::read_to_string(path).unwrap()
    };
    assert!(subtitles("Hello").contains("Hello"));
    assert!(subtitles("Bonjour").contains("Bonjour"));
    assert!(!folder.join("in.srt").exists());
}
