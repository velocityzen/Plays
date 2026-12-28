use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;

use gpui::TestAppContext;
use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::files::permissions_hold_here;
use crate::testing;

const BASS: &str = "Filter 1: ON PK Fc 31.25 Hz Gain 6 dB Q 1.414\n";

fn bass(gain: f32) -> Bands {
    Bands::FLAT.with_gain(0, gain)
}

/// The app with a folder named for the test, and the folder of its presets,
/// which is there but empty: the user deleted the default ones.
fn with_folder(name: &str, cx: &mut TestAppContext) -> PathBuf {
    let folder = Folder::for_test(name);
    let presets = folder.file(FOLDER).unwrap();
    fs::create_dir_all(&presets).unwrap();
    cx.update(|cx| cx.set_global(Presets::load(&folder)));
    presets
}

fn names(cx: &mut TestAppContext) -> Vec<String> {
    cx.update(|cx| {
        Presets::refresh(cx);
        names_in(Presets::of(cx))
    })
}

fn names_in(presets: &Presets) -> Vec<String> {
    presets.iter().map(|(name, _)| name.to_owned()).collect()
}

/// The names of the presets that Plays comes with, sorted.
fn default_names() -> Vec<String> {
    let mut names = DEFAULT_PRESETS.map(|(name, _)| name.to_owned()).to_vec();
    names.sort();
    names
}

fn add_defaults(cx: &mut TestAppContext) -> io::Result<()> {
    cx.update(Presets::add_defaults)
}

/// Presets with these names, each with all bands at its gain.
fn with(presets: &[(&str, f32)]) -> Presets {
    let presets = presets.iter();
    Presets::holding(presets.map(|&(name, gain)| (name, Bands::new([gain; media::BANDS]))))
}

/// On the first start, each preset that Plays comes with is a file. The user
/// can change and delete them, and they stay so.
#[gpui::test]
fn the_default_presets_are_files_from_the_first_start(cx: &mut TestAppContext) {
    let app = Folder::for_test("presets-first-start");
    let folder = app.file(FOLDER).unwrap();
    cx.update(|cx| cx.set_global(Presets::load(&app)));
    let files = default_names().into_iter().map(|name| name + ".txt");
    assert_eq!(files_in(&folder), files.collect());
    assert_eq!(names(cx), default_names());
    let again = Presets::load(&app);
    for (name, gains) in DEFAULT_PRESETS {
        let bands = again.named(name).unwrap().bands;
        assert_eq!(bands.gains(), gains, "{name}: as its file says");
    }

    cx.update(|cx| Presets::delete("Rock", cx)).unwrap();
    save("Jazz", 2.0, cx);
    let kept = names(cx);
    assert_eq!(kept.len(), DEFAULT_PRESETS.len() - 1);
    assert!(!kept.contains(&"Rock".to_owned()));
    let again = Presets::load(&app);
    assert_eq!(names_in(&again), kept, "not back at the next start");
    assert_eq!(again.named("Jazz").unwrap().bands, bass(2.0));

    // With none left, there are none.
    for name in kept {
        cx.update(|cx| Presets::delete(&name, cx)).unwrap();
    }
    assert_eq!(names_in(&Presets::load(&app)), [""; 0]);
}

/// Only the default presets that are missing are added. What has the name of
/// one stays as it is, also a file that is no preset.
#[gpui::test]
fn missing_default_presets_are_added(cx: &mut TestAppContext) {
    let folder = with_folder("presets-defaults", cx);
    save("My Room", 1.0, cx);
    save("ROCK", 2.0, cx);
    fs::write(folder.join("Flat.txt"), "Buy milk").unwrap();
    assert!(cx.update(|cx| {
        Presets::refresh(cx);
        Presets::of(cx).misses_defaults()
    }));
    add_defaults(cx).unwrap();
    let mut all = default_names();
    all.retain(|name| !["Rock", "Flat"].contains(&name.as_str()));
    all.extend(["My Room".to_owned(), "ROCK".to_owned()]);
    all.sort();
    assert_eq!(names(cx), all);
    assert_eq!(gain_of("ROCK", cx), Some(2.0));
    assert_eq!(gain_of("My Room", cx), Some(1.0));
    let flat = fs::read_to_string(folder.join("Flat.txt")).unwrap();
    assert_eq!(flat, "Buy milk");
    assert_eq!(files_in(&folder).len(), all.len() + 1);

    // With none missing, nothing changes, and nobody is told so.
    let told = std::rc::Rc::new(std::cell::Cell::new(false));
    let tell = told.clone();
    let _watch = cx.update(|cx| cx.observe_global::<Presets>(move |_| tell.set(true)));
    assert!(!cx.read(|cx| Presets::of(cx).misses_defaults()));
    add_defaults(cx).unwrap();
    assert_eq!(names(cx), all);
    assert!(!told.get());

    // One that's deleted in the folder is missing again.
    fs::remove_file(folder.join("Jazz.txt")).unwrap();
    add_defaults(cx).unwrap();
    assert_eq!(names(cx), all);
    assert!(told.get());
    // So are all of them, without the folder.
    fs::remove_dir_all(&folder).unwrap();
    add_defaults(cx).unwrap();
    assert_eq!(names(cx), default_names());
}

/// Where Plays can't write, it starts without presets and says why there are
/// none to add.
#[gpui::test]
fn default_presets_that_cant_be_written_say_so(cx: &mut TestAppContext) {
    let app = Folder::for_test("presets-first-start-locked");
    let folder = app.file(FOLDER).unwrap();
    let parent = folder.parent().unwrap();
    // A file is where the folder of the app has to be.
    fs::create_dir_all(parent.parent().unwrap()).unwrap();
    let _ = fs::remove_dir_all(parent);
    fs::write(parent, "").unwrap();
    cx.update(|cx| cx.set_global(Presets::load(&app)));
    assert_eq!(names(cx), [""; 0]);
    assert!(add_defaults(cx).is_err());
    assert_eq!(names(cx), [""; 0]);
    fs::remove_file(parent).unwrap();
    add_defaults(cx).unwrap();
    assert_eq!(names(cx), default_names());
}

#[test]
fn a_preset_is_found_by_its_name_or_its_bands() {
    let presets = with(&[("Bass Boost", 3.0), ("Kitchen", 1.0), ("Like Kitchen", 1.0)]);
    let named = |name: &str| presets.named(name).map(|preset| preset.name);
    assert_eq!(named("bass boost").as_deref(), Some("Bass Boost"));
    assert_eq!(named(" KITCHEN ").as_deref(), Some("Kitchen"));
    assert_eq!(named("Bass"), None);
    assert_eq!(named(""), None);
    let of = |gain: f32| {
        let preset = presets.with_bands(Bands::new([gain; media::BANDS]));
        preset.map(|preset| preset.name)
    };
    assert_eq!(of(3.0).as_deref(), Some("Bass Boost"));
    assert_eq!(of(1.0).as_deref(), Some("Kitchen"), "the first of them");
    assert_eq!(of(5.0), None);

    // Files can have names that are the same but for their case.
    let presets = with(&[("ROOM", 1.0), ("Room", 2.0)]);
    for name in ["ROOM", "Room"] {
        assert_eq!(presets.named(name).unwrap().name, name);
    }
    assert_eq!(presets.named("room").unwrap().name, "ROOM");
}

fn gain_of(name: &str, cx: &mut TestAppContext) -> Option<f32> {
    cx.update(|cx| {
        Presets::refresh(cx);
        let mut presets = Presets::of(cx).iter();
        let found = presets.find(|&(other, _)| other == name);
        found.map(|(_, bands)| bands.gains()[0])
    })
}

fn save(name: &str, gain: f32, cx: &mut TestAppContext) {
    cx.update(|cx| Presets::save(name, bass(gain), cx)).unwrap();
}

/// The names of the files in `folder`.
fn files_in(folder: &Path) -> BTreeSet<String> {
    (fs::read_dir(folder).unwrap())
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect()
}

#[gpui::test]
fn a_preset_is_a_file_that_other_programs_read(cx: &mut TestAppContext) {
    let folder = with_folder("presets-saved", cx);
    assert_eq!(names(cx), [""; 0], "none yet");
    save("My Room", 3.5, cx);
    let text = fs::read_to_string(folder.join("My Room.txt")).unwrap();
    assert!(
        text.contains("Filter 1: ON PK Fc 31.25 Hz Gain 3.5 dB Q 1.414"),
        "{text}"
    );

    // It's there as Plays starts again.
    let again = Presets::load(&Folder::for_path(folder.parent().unwrap()));
    assert_eq!(again.iter().collect::<Vec<_>>(), [("My Room", bass(3.5))]);

    cx.update(|cx| Presets::delete("My Room", cx)).unwrap();
    assert_eq!((names(cx), files_in(&folder).len()), (Vec::new(), 0));
    // Gone already, it's deleted all the same.
    cx.update(|cx| Presets::delete("My Room", cx)).unwrap();
}

#[gpui::test]
fn a_preset_saved_in_another_case_is_the_same_one(cx: &mut TestAppContext) {
    let folder = with_folder("presets-case", cx);
    save("Kitchen", 1.0, cx);
    save("KITCHEN", 2.0, cx);
    assert_eq!(names(cx), ["KITCHEN"]);
    assert_eq!(gain_of("KITCHEN", cx), Some(2.0));
    assert_eq!(
        files_in(&folder),
        BTreeSet::from(["KITCHEN.txt".to_owned()])
    );
}

/// Where a file system has both, saving one leaves the other.
#[gpui::test]
fn presets_that_differ_only_in_case_stay_apart(cx: &mut TestAppContext) {
    let both = [("Bass", bass(1.)), ("bass", bass(2.))];
    cx.update(|cx| cx.set_global(Presets::holding(both)));
    save("bass", 3., cx);
    assert_eq!(names(cx), ["Bass", "bass"]);
    assert_eq!(gain_of("Bass", cx), Some(1.));
    assert_eq!(gain_of("bass", cx), Some(3.));
}

/// What the user does to the files shows the next time the presets do, and
/// tells who watches them only if a preset changed.
#[gpui::test]
fn files_that_the_user_changes_are_read_again(cx: &mut TestAppContext) {
    let folder = with_folder("presets-changed", cx);
    save("Kitchen", 1.0, cx);
    let told = std::rc::Rc::new(std::cell::Cell::new(0));
    let counted = told.clone();
    let _watch =
        cx.update(|cx| cx.observe_global::<Presets>(move |_| counted.set(counted.get() + 1)));
    assert_eq!(names(cx), ["Kitchen"]);
    assert_eq!(told.take(), 0, "nothing changed");

    fs::write(folder.join("Headphones.TXT"), BASS).unwrap();
    assert_eq!(names(cx), ["Headphones", "Kitchen"]);
    assert_eq!(gain_of("Headphones", cx), Some(6.0));
    assert_eq!(told.take(), 1);

    fs::write(
        folder.join("Kitchen.txt"),
        BASS.replace("Gain 6", "Gain -4"),
    )
    .unwrap();
    assert_eq!(gain_of("Kitchen", cx), Some(-4.0));
    fs::rename(folder.join("Kitchen.txt"), folder.join("Attic.txt")).unwrap();
    fs::remove_file(folder.join("Headphones.TXT")).unwrap();
    assert_eq!(names(cx), ["Attic"]);
    fs::remove_dir_all(&folder).unwrap();
    assert_eq!(names(cx), [""; 0]);
}

/// What can't be read now stays as it was, or is read again later.
#[gpui::test]
fn what_cant_be_read_isnt_forgotten(cx: &mut TestAppContext) {
    if !permissions_hold_here() {
        return;
    }
    let lock = |path: &Path, mode| {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    };
    let folder = with_folder("presets-unread", cx);
    save("Bass", 6., cx);
    lock(&folder, 0o000);
    assert_eq!(gain_of("Bass", cx), Some(6.));
    lock(&folder, 0o700);
    let file = folder.join("Other.txt");
    fs::write(&file, BASS).unwrap();
    lock(&file, 0o000);
    assert_eq!(names(cx), ["Bass"]);
    let stamp = cx.read(|cx| Presets::of(cx).files["Other"].stamp);
    assert_eq!(stamp, None, "read each time until it can be");
    lock(&file, 0o600);
    assert_eq!(names(cx), ["Bass", "Other"]);
    // Gone, they are.
    fs::remove_dir_all(&folder).unwrap();
    assert_eq!(names(cx), [""; 0]);
}

#[gpui::test]
fn what_is_no_preset_is_left_out_and_left_alone(cx: &mut TestAppContext) {
    let folder = with_folder("presets-odd", cx);
    save("Good", 1.0, cx);
    let odd = [
        ("notes.txt", "Buy milk"),
        ("Good.txt.bak", BASS),
        (".hidden.txt", BASS),
        (" spaced .txt", BASS),
        ("other.eqf", BASS),
    ];
    for (name, text) in odd {
        fs::write(folder.join(name), text).unwrap();
    }
    let huge = format!("{BASS}{}", "#".repeat(1 << 20));
    fs::write(folder.join("huge.txt"), huge).unwrap();
    fs::create_dir(folder.join("folder.txt")).unwrap();
    std::os::unix::fs::symlink(folder.join("gone"), folder.join("link.txt")).unwrap();
    let pipe = std::ffi::CString::new(folder.join("pipe.txt").to_str().unwrap()).unwrap();
    // SAFETY: the path is a C string that lives through the call.
    assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
    assert_eq!(names(cx), ["Good"]);
    assert_eq!(files_in(&folder).len(), 1 + odd.len() + 4);

    // Saving a preset by the name of such a file keeps what it says.
    save("notes", 2.0, cx);
    assert_eq!(names(cx), ["Good", "notes"]);
    let kept = fs::read_to_string(folder.join("notes.txt.bad")).unwrap();
    assert_eq!(kept, "Buy milk");
}

#[gpui::test]
fn a_file_is_copied_as_it_is_under_a_name_of_its_own(cx: &mut TestAppContext) {
    let folder = with_folder("presets-added", cx);
    let elsewhere = Folder::for_test("presets-elsewhere").file("in").unwrap();
    fs::create_dir_all(&elsewhere).unwrap();
    let add = |name: &str, text: &str, cx: &mut TestAppContext| {
        let path = elsewhere.join(name);
        fs::write(&path, text).unwrap();
        cx.update(|cx| Presets::add_file(&path, cx))
            .map(|preset| (preset.name, preset.bands.gains()[0]))
    };
    let added = |name: &str, gain: f32| Ok((name.to_owned(), gain));
    let commented = format!("# From my desk\n{BASS}");
    assert_eq!(add("HD 600.txt", &commented, cx), added("HD 600", 6.0));
    let copy = fs::read_to_string(folder.join("HD 600.txt")).unwrap();
    assert_eq!(copy, commented);

    // The same again is that one; another with its name gets a number.
    assert_eq!(add("hd 600.cfg", BASS, cx), added("HD 600", 6.0));
    let quieter = BASS.replace("Gain 6", "Gain 2");
    assert_eq!(add("HD 600.txt", &quieter, cx), added("HD 600 2", 2.0));
    assert_eq!(add("HD 600.txt", &quieter, cx), added("HD 600 2", 2.0));
    assert_eq!(add("Rock.txt", BASS, cx), added("Rock", 6.0));
    assert_eq!(add("rock.txt", &quieter, cx), added("rock 2", 2.0));
    assert_eq!(add("...", BASS, cx), added("Preset", 6.0));
    // One that's in the folder already is just taken.
    let there = cx.update(|cx| Presets::add_file(&folder.join("Rock.txt"), cx));
    assert_eq!(there.unwrap().name, "Rock");
    let all = ["HD 600", "HD 600 2", "Preset", "Rock", "rock 2"];
    assert_eq!(names(cx), all);
    assert_eq!(files_in(&folder).len(), all.len());

    // A file there without a preset stays, though it has the name.
    fs::write(folder.join("Desk.txt"), "Buy milk").unwrap();
    assert_eq!(add("Desk.txt", BASS, cx), added("Desk 2", 6.0));
    assert_eq!(
        fs::read_to_string(folder.join("Desk.txt")).unwrap(),
        "Buy milk"
    );
}

/// A file of another program is kept as one of Equalizer APO, which is what
/// the folder has.
#[gpui::test]
fn a_file_of_another_program_becomes_one_of_equalizer_apo(cx: &mut TestAppContext) {
    let folder = with_folder("presets-converted", cx);
    let elsewhere = Folder::for_test("presets-others").file("in").unwrap();
    fs::create_dir_all(&elsewhere).unwrap();
    let mut winamp = b"Winamp EQ library file v1.1\x1a!--Entry1".to_vec();
    winamp.resize(31 + 257, 0);
    winamp.extend([47; 11]);
    let band = r#"{"type": "Bell", "frequency": 1000, "gain": -6, "q": 1.5, "mute": false}"#;
    let easy_effects =
        format!(r#"{{"output": {{"equalizer#0": {{"left": {{"band0": {band}}}}}}}}}"#);
    for (name, contents) in [
        ("Quiet.eqf", winamp.clone()),
        ("Quieter.feq", "-6\r\n".repeat(18).into_bytes()),
        ("Softer.json", easy_effects.into_bytes()),
    ] {
        let path = elsewhere.join(name);
        fs::write(&path, &contents).unwrap();
        let added = cx.update(|cx| Presets::add_file(&path, cx)).unwrap();
        assert_eq!(added.name, name.split('.').next().unwrap());
        assert!(added.bands.gains()[5] < -1.0, "{added:?}");
        let kept = folder.join(&added.name).with_extension("txt");
        let kept = fs::read_to_string(kept).unwrap();
        assert_eq!(kept, added.bands.to_preset_file(), "{name}");
        assert_eq!(fs::read(&path).unwrap(), contents, "it stays as it is");
        assert_eq!(bands_in(kept.as_bytes()), Ok(added.bands), "{name}");
        // The same again is that one.
        let again = cx.update(|cx| Presets::add_file(&path, cx));
        assert_eq!(again, Ok(added));
    }
    assert_eq!(names(cx), ["Quiet", "Quieter", "Softer"]);
    assert_eq!(files_in(&folder).len(), 3);

    // A library has more than one, so it's not clear which is meant.
    let library = [&winamp[..], &winamp[31..]].concat();
    let path = elsewhere.join("winamp.q1");
    fs::write(&path, library).unwrap();
    let why = cx.update(|cx| Presets::add_file(&path, cx)).unwrap_err();
    assert_eq!(why, "Can't load winamp.q1: it has 2 presets, not one");
    assert_eq!(files_in(&folder).len(), 3);
}

#[gpui::test]
fn a_file_without_a_preset_isnt_added_saying_why(cx: &mut TestAppContext) {
    let folder = with_folder("presets-refused", cx);
    let elsewhere = Folder::for_test("presets-wrong").file("in").unwrap();
    fs::create_dir_all(&elsewhere).unwrap();
    let why = |path: PathBuf, cx: &mut TestAppContext| {
        cx.update(|cx| Presets::add_file(&path, cx)).unwrap_err()
    };
    let notes = elsewhere.join("notes.txt");
    fs::write(&notes, "Buy milk").unwrap();
    assert_eq!(
        why(notes, cx),
        "Can't load notes.txt: it has no filters of an equalizer"
    );
    let picture = elsewhere.join("picture.png");
    fs::write(&picture, vec![0xff; 2 << 20]).unwrap();
    assert_eq!(
        why(picture, cx),
        "Can't load picture.png: it's too large for a preset"
    );
    assert_eq!(why(elsewhere.clone(), cx), "Can't load in: it's not a file");
    let gone = why(elsewhere.join("gone.txt"), cx);
    assert!(
        gone.starts_with("Can't load gone.txt: No such file"),
        "{gone}"
    );
    assert_eq!(files_in(&folder).len(), 0, "nothing was written");
}

#[gpui::test]
fn a_folder_that_cant_be_written_says_so_and_changes_nothing(cx: &mut TestAppContext) {
    if !permissions_hold_here() {
        return;
    }
    let folder = with_folder("presets-locked", cx);
    save("Kitchen", 1.0, cx);
    let lock = |mode: u32| {
        fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
    };
    lock(0o500);
    let outcomes = cx.update(|cx| {
        [
            Presets::save("Attic", bass(1.0), cx),
            Presets::save("kitchen", bass(1.0), cx),
            Presets::delete("Kitchen", cx),
        ]
        .map(|done| done.is_err())
    });
    lock(0o700);
    assert_eq!(outcomes, [true; 3]);
    assert_eq!(names(cx), ["Kitchen"]);
    assert_eq!(gain_of("Kitchen", cx), Some(1.0));
}

/// Without a folder, as in tests, presets are kept as long as the app runs.
#[gpui::test]
fn without_a_folder_presets_are_only_kept_here(cx: &mut TestAppContext) {
    let (_, cx) = testing::start(cx);
    let count = |cx: &App| Presets::of(cx).iter().count();
    let defaults = DEFAULT_PRESETS.len();
    TestAppContext::update(&cx, |cx| {
        Presets::save("Kitchen", bass(1.0), cx).unwrap();
        Presets::refresh(cx);
        assert_eq!(count(cx), defaults + 1);
        assert!(Presets::folder(cx).is_err());
        Presets::delete("Kitchen", cx).unwrap();
        Presets::delete("Rock", cx).unwrap();
        Presets::refresh(cx);
        assert_eq!(count(cx), defaults - 1);
        Presets::add_defaults(cx).unwrap();
        assert_eq!(count(cx), defaults);
    });
}

/// Whatever a file is called, its preset gets a name that a preset can have
/// and that none has yet.
#[hegel::test]
fn a_file_gets_a_name_that_is_free(tc: TestCase) {
    let mut presets = Presets::default();
    for gain in 0..tc.draw(gs::integers::<u8>().min_value(1).max_value(5)) {
        let stem: String = tc.draw(hegel::one_of!(
            gs::sampled_from(vec![
                "Rock".to_owned(),
                "a".repeat(63),
                "ß".to_owned(),
                ". \u{3000}Rock ".to_owned(),
            ]),
            gs::text().max_size(90),
        ));
        let bands = bass(f32::from(gain));
        let base = name_for(Path::new(&format!("{stem}.txt")));
        let (name, is_there) = free_name(&base, bands, &presets);
        assert!(!is_there, "no other has these bands");
        assert_eq!(valid_name(&name).as_ref(), Ok(&name));
        let before = presets.iter().count();
        presets.keep(&name, bands, &[]).unwrap();
        assert_eq!(presets.iter().count(), before + 1);
        assert_eq!(presets.named(&name).unwrap().bands, bands);
        assert_eq!(free_name(&base, bands, &presets), (name, true));
    }
}
