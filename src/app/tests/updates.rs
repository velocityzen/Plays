//! Checking for updates, downloading them and installing one, from a
//! source of the test's own.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::atomic::AtomicUsize;
use std::{fs, io};

use gpui::TestAppContext;
use parking_lot::Mutex;

use super::*;
use crate::api::{self, Invocation};
use crate::settings::Save;
use crate::testing;

/// What a fake gives, or how it fails, made anew each time it's asked.
type Goes<T> = Mutex<Result<T, fn() -> Error>>;

/// A feed, as the test has it: what each check finds, how downloading and
/// installing go, and how many times each was asked.
struct Fake {
    finds: Goes<Option<Found>>,
    downloads: Goes<()>,
    installs: Goes<()>,
    checked: AtomicUsize,
    downloaded: AtomicUsize,
    installed: AtomicUsize,
}

impl Fake {
    fn finding(found: Option<Found>) -> Arc<Self> {
        Arc::new(Self {
            finds: Mutex::new(Ok(found)),
            downloads: Mutex::new(Ok(())),
            installs: Mutex::new(Ok(())),
            checked: AtomicUsize::new(0),
            downloaded: AtomicUsize::new(0),
            installed: AtomicUsize::new(0),
        })
    }

    fn checked(&self) -> usize {
        self.checked.load(Ordering::Relaxed)
    }

    fn installed(&self) -> usize {
        self.installed.load(Ordering::Relaxed)
    }
}

impl Source for Fake {
    fn check(self: Arc<Self>) -> Result<Option<(Found, Download)>, Error> {
        self.checked.fetch_add(1, Ordering::Relaxed);
        let found = self.finds.lock().clone().map_err(|error| error())?;
        Ok(found.map(|found| {
            let download: Download = Box::new(move |progress, _| {
                self.downloaded.fetch_add(1, Ordering::Relaxed);
                for done in [0, 10, 500, 501, 1_000] {
                    progress(done, 1_000);
                }
                self.downloads.lock().map_err(|error| error())?;
                let swap: Swap = Box::new(move || {
                    self.installed.fetch_add(1, Ordering::Relaxed);
                    self.installs.lock().map_err(|error| error())
                });
                Ok(swap)
            });
            (found, download)
        }))
    }

    fn installed_at(&self) -> PathBuf {
        "/Applications/Plays.app".into()
    }
}

fn found() -> Found {
    let release = Release {
        version: Version::new(9, 0, 0),
        published: 0,
        notes: "## 9.0.0\n\n- Plays more.".into(),
        downloads: BTreeMap::new(),
    };
    Found {
        version: release.version.clone(),
        releases: vec![release],
        size: 1_000,
    }
}

thread_local! {
    /// Where Plays was started again from each time, on the test's thread.
    static RESTARTS: RefCell<Vec<Option<PathBuf>>> = const { RefCell::new(Vec::new()) };
}

fn restarted(_: &mut App, from: Option<PathBuf>) {
    RESTARTS.with(|restarts| restarts.borrow_mut().push(from));
}

fn restarts() -> usize {
    RESTARTS.with(|restarts| restarts.borrow().len())
}

/// Where Plays was last started again from, if it was said.
fn restarted_from() -> Option<PathBuf> {
    RESTARTS.with(|restarts| restarts.borrow().last().cloned().flatten())
}

/// Updates from `fake`, with `settings`.
fn start(fake: &Arc<Fake>, settings: Settings, cx: &mut TestAppContext) {
    let source: Arc<dyn Source> = fake.clone();
    cx.update(|cx| {
        cx.set_global(settings);
        start_with(Ok(source), restarted, cx);
    });
}

/// Check, and let it all run.
fn check_now(cx: &mut TestAppContext) {
    cx.update(check);
    cx.run_until_parked();
}

fn state_now(cx: &mut TestAppContext) -> State {
    cx.update(|cx| state(cx))
}

#[gpui::test]
fn without_a_source_updates_are_off_and_say_why(cx: &mut TestAppContext) {
    cx.update(|cx| {
        assert_eq!(
            state(cx),
            State::Off("this build of Plays doesn't update itself".into())
        );
        cx.set_global(Settings::default());
        start_with(
            Err("Flatpak installed it, and updates it".into()),
            restarted,
            cx,
        );
        check(cx);
        assert_eq!(
            state(cx),
            State::Off("Flatpak installed it, and updates it".into())
        );
    });
    cx.executor().advance_clock(CHECK_INTERVAL * 2);
    cx.run_until_parked();
    assert!(matches!(state_now(cx), State::Off(_)));
}

#[gpui::test]
fn a_check_that_finds_nothing_is_up_to_date(cx: &mut TestAppContext) {
    let fake = Fake::finding(None);
    start(&fake, Settings::default(), cx);
    assert_eq!(state_now(cx), State::Idle);
    check_now(cx);
    assert_eq!(state_now(cx), State::UpToDate);
    assert_eq!(fake.checked(), 1);
    assert_eq!(fake.downloaded.load(Ordering::Relaxed), 0);
}

#[gpui::test]
fn an_update_found_downloads_saying_how_far_then_is_ready(cx: &mut TestAppContext) {
    let fake = Fake::finding(Some(found()));
    start(&fake, Settings::default(), cx);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let _watching = cx.update(|cx| {
        let seen = Rc::clone(&seen);
        cx.observe_global::<Updates>(move |cx| seen.borrow_mut().push(state(cx)))
    });
    check_now(cx);
    let downloading = |done| State::Downloading {
        found: found(),
        done,
    };
    assert_eq!(
        *seen.borrow(),
        [
            State::Checking,
            downloading(0),
            downloading(0),
            downloading(10),
            downloading(500),
            downloading(1_000),
            State::Ready(found()),
        ],
        "a percent at a time"
    );
    assert_eq!(state_now(cx).found(), Some(&found()));
}

#[gpui::test]
fn what_fails_says_why_and_can_be_checked_again(cx: &mut TestAppContext) {
    let fake = Fake::finding(None);
    *fake.finds.lock() = Err(|| updater::Error::Expired.into());
    start(&fake, Settings::default(), cx);
    check_now(cx);
    assert_eq!(
        state_now(cx),
        State::Failed("can't update: the feed is out of date".into())
    );

    *fake.finds.lock() = Ok(Some(found()));
    *fake.downloads.lock() = Err(|| updater::Error::Update("it's cut short".into()).into());
    check_now(cx);
    assert_eq!(
        state_now(cx),
        State::Failed("can't update: the update doesn't apply: it's cut short".into())
    );

    *fake.downloads.lock() = Ok(());
    check_now(cx);
    assert_eq!(state_now(cx), State::Ready(found()));
    assert_eq!(fake.checked(), 3);
}

#[gpui::test]
fn an_update_ready_isnt_checked_past(cx: &mut TestAppContext) {
    let fake = Fake::finding(Some(found()));
    start(&fake, Settings::default(), cx);
    check_now(cx);
    check_now(cx);
    cx.executor().advance_clock(CHECK_INTERVAL * 3);
    cx.run_until_parked();
    assert_eq!(fake.checked(), 1);
    assert_eq!(state_now(cx), State::Ready(found()));
}

#[gpui::test]
fn plays_checks_a_minute_after_starting_then_once_a_day(cx: &mut TestAppContext) {
    let fake = Fake::finding(None);
    start(&fake, Settings::default(), cx);
    cx.executor()
        .advance_clock(FIRST_CHECK_DELAY - Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(fake.checked(), 0);
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(fake.checked(), 1);
    cx.executor().advance_clock(CHECK_INTERVAL - POLL_INTERVAL);
    cx.run_until_parked();
    assert_eq!(fake.checked(), 1, "not until a day's gone by");
    cx.executor().advance_clock(POLL_INTERVAL);
    cx.run_until_parked();
    assert_eq!(fake.checked(), 2);
}

#[gpui::test]
fn a_check_by_hand_puts_the_next_off_a_day(cx: &mut TestAppContext) {
    let fake = Fake::finding(None);
    start(&fake, Settings::default(), cx);
    check_now(cx);
    cx.executor()
        .advance_clock(FIRST_CHECK_DELAY + POLL_INTERVAL);
    cx.run_until_parked();
    assert_eq!(fake.checked(), 1);
}

#[gpui::test]
fn plays_doesnt_check_by_itself_once_settings_say_not_to(cx: &mut TestAppContext) {
    let fake = Fake::finding(None);
    let settings = Settings {
        check_for_updates: false,
        ..Settings::default()
    };
    start(&fake, settings, cx);
    cx.executor().advance_clock(CHECK_INTERVAL * 2);
    cx.run_until_parked();
    assert_eq!(fake.checked(), 0);
    check_now(cx);
    assert_eq!(fake.checked(), 1, "but when asked");
}

#[gpui::test]
fn restarting_installs_the_update_and_starts_plays_again(cx: &mut TestAppContext) {
    let fake = Fake::finding(Some(found()));
    start(&fake, Settings::default(), cx);
    check_now(cx);
    let before = restarts();
    cx.update(restart).unwrap();
    assert_eq!(fake.installed(), 1);
    assert_eq!(restarts(), before + 1);
    let from = (!cfg!(target_os = "macos")).then(|| fake.installed_at());
    assert_eq!(restarted_from(), from, "macOS's bundle opens again");
    assert_eq!(state_now(cx), State::Installed(found()));
    // And once it's installed, nothing is installed again as it quits.
    cx.quit();
    assert_eq!(fake.installed(), 1);
}

#[gpui::test]
fn restarting_with_no_update_ready_is_refused(cx: &mut TestAppContext) {
    let fake = Fake::finding(None);
    start(&fake, Settings::default(), cx);
    check_now(cx);
    let before = restarts();
    let restarting = cx.update(|cx| api::run(Invocation::new("app.restart_to_update"), cx));
    let refused = restarting.unwrap_err().to_string();
    assert!(
        refused.contains("No update is ready to install"),
        "{refused}"
    );
    assert_eq!((fake.installed(), restarts()), (0, before));
}

#[gpui::test]
fn an_update_that_cant_be_installed_says_why_and_plays_goes_on(cx: &mut TestAppContext) {
    let fake = Fake::finding(Some(found()));
    *fake.installs.lock() = Err(|| updater::Error::Permission("/Applications".into()).into());
    start(&fake, Settings::default(), cx);
    check_now(cx);
    let before = restarts();
    let restarting = cx.update(restart);
    assert_eq!(
        restarting,
        Err("can't update: /Applications can't be written to".into())
    );
    assert_eq!(restarts(), before);
    assert_eq!(
        state_now(cx),
        State::Failed("can't update: /Applications can't be written to".into())
    );
    // It isn't tried again, neither by hand nor as Plays quits, until a
    // check gives another.
    assert_eq!(
        cx.update(restart),
        Err("no update is ready to install".into())
    );
    assert_eq!(fake.installed(), 1);
    *fake.installs.lock() = Ok(());
    check_now(cx);
    assert_eq!(state_now(cx), State::Ready(found()));
    cx.quit();
    assert_eq!(fake.installed(), 2);
}

#[gpui::test]
fn an_update_ready_is_installed_as_plays_quits(cx: &mut TestAppContext) {
    let fake = Fake::finding(Some(found()));
    start(&fake, Settings::default(), cx);
    check_now(cx);
    cx.quit();
    assert_eq!(fake.installed(), 1);
}

#[gpui::test]
fn nothing_is_installed_as_plays_quits_with_no_update_ready(cx: &mut TestAppContext) {
    let fake = Fake::finding(None);
    start(&fake, Settings::default(), cx);
    check_now(cx);
    cx.quit();
    assert_eq!(fake.installed(), 0);
}

#[gpui::test]
fn an_update_ready_is_said_in_a_note_that_stays_until_dismissed(cx: &mut TestAppContext) {
    let (_, mut window) = testing::start(cx);
    let fake = Fake::finding(Some(found()));
    start(&fake, Settings::default(), cx);
    assert!(!testing::shows(&mut window, "update-ready"));
    check_now(cx);
    assert!(testing::shows(&mut window, "update-ready"), "said");
    cx.executor().advance_clock(Duration::from_secs(60 * 60));
    cx.run_until_parked();
    assert!(
        testing::shows(&mut window, "update-ready"),
        "and still said"
    );

    testing::click(&mut window, "update-dismiss");
    assert!(!testing::shows(&mut window, "update-ready"), "dismissed");
    assert_eq!(state_now(cx), State::Ready(found()), "About still says it");
    assert_eq!(fake.installed(), 0);
}

#[gpui::test]
fn restart_now_in_the_note_installs_the_update_and_starts_plays_again(cx: &mut TestAppContext) {
    let (_, mut window) = testing::start(cx);
    let fake = Fake::finding(Some(found()));
    start(&fake, Settings::default(), cx);
    check_now(cx);
    let before = restarts();
    testing::click(&mut window, "update-restart");
    assert_eq!(fake.installed(), 1);
    assert_eq!(restarts(), before + 1);
    assert_eq!(state_now(cx), State::Installed(found()));
    assert!(!testing::shows(&mut window, "update-ready"));
}

#[gpui::test]
fn an_update_ready_isnt_said_with_notes_hidden(cx: &mut TestAppContext) {
    let (_, mut window) = testing::start(cx);
    let fake = Fake::finding(Some(found()));
    start(&fake, Settings::default(), cx);
    let notes = |shown, cx: &mut TestAppContext| {
        cx.update(|cx| Settings::update(cx, Save::Later, |s| s.over_video.notes = shown));
        cx.run_until_parked();
    };
    notes(false, cx);
    check_now(cx);
    assert_eq!(state_now(cx), State::Ready(found()));
    assert!(!testing::shows(&mut window, "update-ready"), "hidden");
    notes(true, cx);
    assert!(testing::shows(&mut window, "update-ready"), "shown again");
}

#[gpui::test]
fn an_update_ready_is_said_over_the_block_keys_go_to_above_its_notes(cx: &mut TestAppContext) {
    let (window, mut visual) = testing::start(cx);
    window
        .update(cx, |player_window, _, cx| {
            player_window.open_paths(vec![testing::fixture("clip.mp4")], cx);
        })
        .unwrap();
    cx.run_until_parked();
    let block = window
        .read_with(cx, |player_window, _| player_window.active_player())
        .unwrap()
        .unwrap();
    let fake = Fake::finding(Some(found()));
    start(&fake, Settings::default(), cx);
    check_now(cx);
    assert!(testing::shows(&mut visual, "update-ready"));

    block.update(cx, |view, cx| view.note_change("Volume 50%", cx));
    assert!(testing::shows(&mut visual, "update-ready"), "beside it");
    let noted = block.read_with(cx, |view, _| view.noted());
    assert_eq!(noted.as_deref(), Some("Volume 50%"));
    let (update, below) = (
        testing::find(&mut visual, "update-ready"),
        testing::painted(&mut visual)
            .into_iter()
            .find(|(text, _)| text == "Volume 50%")
            .map(|(_, bounds)| bounds)
            .expect("the shortcut's note is drawn"),
    );
    assert!(update.bottom() <= below.top(), "{update:?} above {below:?}");
}

/// Plays downloaded to a folder of the test's, offered to move to another,
/// with updates off for it.
fn downloaded(test: &str, cx: &mut TestAppContext) -> Moving {
    let folder = crate::files::test_folder(test);
    let from = folder.join("Downloads/Plays.app");
    fs::create_dir_all(from.join("Contents")).unwrap();
    let moving = Moving {
        from,
        destinations: vec![folder.join("Applications")],
        trash: |path| Err(io::Error::other(format!("{} stays", path.display()))),
    };
    cx.update(|cx| {
        cx.set_global(Settings::default());
        start_with(
            Err("It runs where it was downloaded: move it to Applications".into()),
            restarted,
            cx,
        );
        offer_move(moving.clone(), cx);
    });
    moving
}

#[gpui::test]
fn plays_where_it_was_downloaded_offers_to_move_in_a_note_till_not_now(cx: &mut TestAppContext) {
    let (_, mut window) = testing::start(cx);
    assert!(!cx.update(|cx| offers_move(cx)));
    downloaded("updates-move-offer", cx);
    assert!(testing::shows(&mut window, "move-offer"));
    assert!(!testing::shows(&mut window, "update-ready"));
    testing::click(&mut window, "move-not-now");
    assert!(!testing::shows(&mut window, "move-offer"), "put away");
    assert!(cx.update(|cx| offers_move(cx)), "About still offers it");
}

#[gpui::test]
fn plays_moved_to_applications_starts_again_from_there(cx: &mut TestAppContext) {
    let (_, mut window) = testing::start(cx);
    let moving = downloaded("updates-moved", cx);
    let before = restarts();
    testing::click(&mut window, "move-to-applications");
    cx.run_until_parked();
    assert!(moving.destinations[0].join("Plays.app/Contents").is_dir());
    assert!(!moving.from.exists());
    assert_eq!(restarts(), before + 1);
    assert_eq!(
        restarted_from(),
        Some(moving.destinations[0].join("Plays.app"))
    );
    assert!(!cx.update(|cx| offers_move(cx)));
    assert!(!testing::shows(&mut window, "move-offer"));
}

#[gpui::test]
fn plays_that_cant_be_moved_says_why_and_offers_again(cx: &mut TestAppContext) {
    let moving = downloaded("updates-not-moved", cx);
    fs::create_dir_all(moving.destinations[0].join("Plays.app")).unwrap();
    let before = restarts();
    cx.update(move_to_applications);
    assert!(!cx.update(|cx| offers_move(cx)), "not while it's moved");
    cx.run_until_parked();
    let why = format!(
        "it can't be moved to Applications: {}/Plays.app stays",
        moving.destinations[0].display()
    );
    assert_eq!(state_now(cx), State::Off(why));
    assert_eq!(restarts(), before);
    assert!(moving.from.exists());
    assert!(cx.update(|cx| offers_move(cx)));
}

#[gpui::test]
fn plays_installed_isnt_moved(cx: &mut TestAppContext) {
    start(&Fake::finding(None), Settings::default(), cx);
    let (before, state) = (restarts(), state_now(cx));
    cx.update(move_to_applications);
    cx.run_until_parked();
    assert_eq!(restarts(), before);
    assert_eq!(state_now(cx), state);
}
