//! Media files that the tests create with a tool such as `ffmpeg`.
//!
//! The files are in the folder that [`media_folder`] returns. A file is created
//! once, and again only if its recipe or the version of the tool changes.
//! Several tests can request the same file at the same time, because a file is
//! complete before it appears in the folder.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::Debug;
use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::testing::Gate;

/// Returns the folder for the created media: `plays-tests` in the temporary
/// folder of the system.
pub fn media_folder() -> PathBuf {
    std::env::temp_dir().join("plays-tests")
}

/// Returns a damaged copy of the fixture `name`.
///
/// The data of the video packets from the time `from` on, in seconds, is
/// replaced with zeros. Each call creates a new copy, so delete it after the
/// test.
pub fn damaged(name: &str, from: f64) -> PathBuf {
    damaged_within(name, from..f64::INFINITY)
}

/// Returns a damaged copy of the fixture `name`, as [`damaged`] does, with
/// damage only in this range of seconds.
///
/// # Panics
///
/// Panics if the fixture cannot be read or the copy cannot be written.
pub fn damaged_within(name: &str, within: std::ops::Range<f64>) -> PathBuf {
    let path = crate::testing::fixture(name);
    let mut input = ffmpeg_safe::input_file(&path).unwrap();
    let video = input
        .streams()
        .best(ffmpeg_next::media::Type::Video)
        .unwrap();
    let (index, time_base) = (video.index(), f64::from(video.time_base()));
    let damage: Vec<(usize, usize)> = (input.packets())
        .filter(|(stream, packet)| {
            let time = packet
                .pts()
                .or(packet.dts())
                .map(|ts| ts as f64 * time_base);
            stream.index() == index && time.is_some_and(|time| within.contains(&time))
        })
        .map(|(_, packet)| (packet.position() as usize, packet.size()))
        .collect();
    let mut bytes = fs::read(&path).unwrap();
    for (at, size) in damage {
        bytes[at..at + size].fill(0);
    }
    static COPIES: AtomicUsize = AtomicUsize::new(0);
    let copy = COPIES.fetch_add(1, Ordering::Relaxed);
    let copy = media_folder().join(format!("damaged-{}-{copy}-{name}", std::process::id()));
    fs::create_dir_all(media_folder()).unwrap();
    fs::write(&copy, bytes).unwrap();
    copy
}

/// Returns the file `name` that `ffmpeg` creates with these arguments. The
/// path of the file is added as the last argument.
pub fn media(name: &str, args: &[&str]) -> PathBuf {
    made_by("ffmpeg", name, args)
}

/// Returns the file `name` that `program` creates with these arguments. The
/// program must accept the same options as `ffmpeg`.
pub fn made_by(program: &str, name: &str, args: &[&str]) -> PathBuf {
    made_from::<&str>(program, name, &[], args)
}

/// Returns the file `name` that `program` creates from `inputs`.
///
/// Each input is a file name and its contents. The files are written before
/// the program starts. An argument that is the name of an input is replaced
/// with its path.
pub fn made_from<C: AsRef<[u8]> + Debug>(
    program: &str,
    name: &str,
    inputs: &[(&str, C)],
    args: &[&str],
) -> PathBuf {
    made_from_in(&media_folder(), program, name, inputs, args)
}

/// Returns the file `name`, created in `folder` in the same way as
/// [`made_from`] does.
///
/// # Panics
///
/// Panics if the program is not installed, or if it cannot create the file.
pub fn made_from_in<C: AsRef<[u8]> + Debug>(
    folder: &Path,
    program: &str,
    name: &str,
    inputs: &[(&str, C)],
    args: &[&str],
) -> PathBuf {
    ffmpeg_next::init().unwrap();
    made_in(
        folder,
        name,
        &recipe(program, inputs, args),
        running(program, name, inputs, args),
    )
}

/// How `program` makes something from `inputs` and `args`, and which
/// version of it: made another way, or by another version, as after an
/// upgrade, it's made again.
fn recipe(program: &str, inputs: &[(&str, impl Debug)], args: &[&str]) -> String {
    format!("{}: {program} {args:?} {inputs:?}", version(program))
}

/// The first line `program -version` says, as `ffmpeg version 8.0 …`,
/// asked once a run: none where it says none, or can't be run.
fn version(program: &str) -> String {
    static SAID: std::sync::Mutex<BTreeMap<String, String>> =
        std::sync::Mutex::new(BTreeMap::new());
    let mut said = SAID.lock().unwrap_or_else(|err| err.into_inner());
    let line = said.entry(program.to_owned()).or_insert_with(|| {
        let output = Command::new(program).arg("-version").output();
        output
            .ok()
            .and_then(|output| {
                let text = String::from_utf8_lossy(&output.stdout);
                text.lines().next().map(str::to_owned)
            })
            .unwrap_or_default()
    });
    line.clone()
}

/// What runs `program` to make `name`. Its `inputs` are written where it's
/// made, for it alone, and an argument naming one is given its path.
fn running<'a>(
    program: &'a str,
    name: &'a str,
    inputs: &'a [(&str, impl AsRef<[u8]>)],
    args: &'a [&str],
) -> impl FnOnce(&Path) -> Result<(), String> + 'a {
    move |out| {
        let folder = out.parent().unwrap();
        for (input, contents) in inputs {
            fs::write(folder.join(input), contents).map_err(|err| err.to_string())?;
        }
        if let Some(gate) = HELD.with(|held| held.borrow().clone()) {
            gate.pass();
        }
        let args = args.iter().map(|&arg| {
            if inputs.iter().any(|(input, _)| *input == arg) {
                folder.join(arg).into_os_string()
            } else {
                arg.into()
            }
        });
        let output = Command::new(program)
            .args(["-hide_banner", "-loglevel", "error", "-y"])
            .args(args)
            .arg(out)
            .output()
            .map_err(|err| {
                format!(
                    "`{program}` isn't installed ({err}), and the media tests make their files \
                     with it: install it, or leave them out with `cargo test -- --skip media::tests`"
                )
            })?;
        if output.status.success() {
            Ok(())
        } else {
            Err(format!(
                "`{program}` couldn't make {name}: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ))
        }
    }
}

/// Returns the file or folder `name` in `folder`, and creates it with `make`
/// if necessary.
///
/// `recipe` describes how the file is made. If the file exists with the same
/// recipe, `make` is not called. The recipe is stored next to the file, with
/// the extension `.made` added to its name.
///
/// `make` gets a path in a separate folder, with the same file name. The
/// result moves to its place when it is complete. If another test creates the
/// same file, this call waits for it.
///
/// # Panics
///
/// Panics if `make` returns an error, or if the files cannot be written.
pub fn made_in(
    folder: &Path,
    name: &str,
    recipe: &str,
    make: impl FnOnce(&Path) -> Result<(), String>,
) -> PathBuf {
    let path = folder.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut how = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_added_extension("made"))
        .unwrap();
    match how.try_lock() {
        Ok(()) => {}
        // Made by another now: waited for, as a test sees.
        Err(fs::TryLockError::WouldBlock) => {
            WAITED.lock().unwrap().push(path.clone());
            crate::testing::changed();
            how.lock().unwrap();
        }
        Err(fs::TryLockError::Error(err)) => panic!("{err}"),
    }
    let mut was = String::new();
    how.read_to_string(&mut was).unwrap();
    if was == recipe && path.exists() {
        return path;
    }
    let making = making(folder);
    let into = making.join(path.file_name().unwrap());
    let made = make(&into).map(|()| put(&into, &path));
    fs::remove_dir_all(&making).unwrap();
    if let Err(err) = made {
        panic!("{err}");
    }
    how.set_len(0).unwrap();
    how.rewind().unwrap();
    how.write_all(recipe.as_bytes()).unwrap();
    path
}

thread_local! {
    /// Where a making on this thread stops once its inputs are written,
    /// before its program runs, for as long as a test holds it there.
    static HELD: RefCell<Option<Arc<Gate>>> = const { RefCell::new(None) };
}

/// Makes each later creation on this thread wait at `gate`, after its inputs
/// are written and before its program starts.
pub fn hold_makings_at(gate: Arc<Gate>) {
    HELD.with(|held| *held.borrow_mut() = Some(gate));
}

/// Those whose making `made_in` found another making, and waited for.
static WAITED: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// A folder in `folder` to make something in, of its own.
fn making(folder: &Path) -> PathBuf {
    static MADE: AtomicUsize = AtomicUsize::new(0);
    let making = folder.join(".making").join(format!(
        "{}-{}",
        std::process::id(),
        MADE.fetch_add(1, Ordering::Relaxed)
    ));
    // One left by a run cut short, with the same number.
    fs::remove_dir_all(&making).ok();
    fs::create_dir_all(&making).unwrap();
    making
}

/// What was `made` put at `path`, in place of what was there: a folder
/// can't be renamed over another.
fn put(made: &Path, path: &Path) {
    if path.is_dir() {
        fs::remove_dir_all(path).unwrap();
    }
    fs::rename(made, path).unwrap();
}

/// Puts `clip` into the folder of `test`, writes `files` next to it, and
/// returns the new path of the clip.
///
/// Each file is a name and its contents. The folder belongs to this test and
/// this run, so no other test changes the files. The clip is a hard link, or a
/// copy if it is on another disk.
///
/// # Panics
///
/// Panics if a file cannot be linked, copied or written.
pub fn in_own_folder(clip: &Path, test: &str, files: &[(&str, impl AsRef<[u8]>)]) -> PathBuf {
    let folder = crate::testing::test_folder(test);
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join(clip.file_name().unwrap());
    // Copied where it's on another disk, as a fixture may be.
    (fs::hard_link(clip, &path))
        .or_else(|_| fs::copy(clip, &path).map(drop))
        .unwrap();
    for (name, contents) in files {
        fs::write(folder.join(name), contents).unwrap();
    }
    path
}

#[cfg(test)]
#[path = "tests/made.rs"]
mod tests;
