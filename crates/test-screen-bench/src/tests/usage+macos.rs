use std::cell::Cell;
use std::process::Command;

use test_skipped::Need;

use super::*;

/// A process that has come and gone.
fn gone() -> i32 {
    let mut child = Command::new("/usr/bin/true").spawn().unwrap();
    let pid = i32::try_from(child.id()).unwrap();
    child.wait().unwrap();
    pid
}

fn this() -> i32 {
    i32::try_from(std::process::id()).unwrap()
}

#[test]
fn a_process_running_is_accounted_for_and_its_cpu_time_grows() {
    // Busy on one core till it's killed.
    let mut busy = Command::new("/bin/sh")
        .args(["-c", "while :; do :; done"])
        .spawn()
        .unwrap();
    let watched = Watched::new(i32::try_from(busy.id()).unwrap(), decoders());
    let begun = now();
    let before = watched.usage();
    // However long a loaded machine takes to give it a tenth of a second.
    let mut after = watched.usage();
    while after.cpu_seconds - before.cpu_seconds < 0.1 {
        std::thread::yield_now();
        after = watched.usage();
    }
    let ended = now();
    busy.kill().unwrap();
    busy.wait().unwrap();
    assert!(before.footprint > 0, "{before:?}");
    assert_eq!(before.processes, 1, "{before:?}");
    assert!(
        begun <= before.time && before.time <= after.time && after.time <= ended,
        "{begun} {before:?} {after:?} {ended}"
    );
    // Counted in seconds, on one core: no more than passed from before the
    // first reading to after the last, however long either was paused.
    let cpu = after.cpu_seconds - before.cpu_seconds;
    assert!(
        cpu <= ended - begun + 1e-3,
        "{begun} {before:?} {after:?} {ended}"
    );
    // Some of it on performance cores, maybe all, never more.
    let performance = after.performance_seconds - before.performance_seconds;
    assert!(
        (0.0..=cpu + 1e-6).contains(&performance),
        "{before:?} {after:?}"
    );
    assert!(after.performance_seconds <= after.cpu_seconds + 1e-6);
    assert!(after.wakeups >= before.wakeups);
    if after.energy_joules == 0.0 {
        test_skipped::skip(Need::Energy, "no energy counted for a busy process");
        return;
    }
    assert!(
        after.energy_joules > before.energy_joules,
        "{before:?} {after:?}"
    );
}

/// The time is that of the counts, not of what is done before or after them:
/// however long the thread is paused as it reads them, it is halfway.
#[test]
fn the_time_is_halfway_through_reading_the_accounts() {
    for paused in [0.0, 0.5, 8.0] {
        let clock = Cell::new(100.0);
        let account = |pid: i32| {
            clock.set(clock.get() + paused);
            let mut counts = [0; 56];
            counts[ENERGY] = 1_000_000_000;
            counts[FOOTPRINT] = 10;
            counts[IDLE_WAKEUPS] = 2;
            counts[INTERRUPT_WAKEUPS] = 1;
            // The second one is gone since it was listed.
            (pid != 2).then_some(Account {
                uuid: [0; 16],
                counts,
            })
        };
        let usage = used_by(&[1, 2, 3, 4], account, || clock.get());
        assert_eq!(clock.get(), 100.0 + 4.0 * paused, "each is read once");
        assert_eq!(usage.time, 100.0 + 2.0 * paused, "paused {paused}");
        assert_eq!(usage.processes, 3);
        assert_eq!((usage.footprint, usage.wakeups), (30, 9));
        assert_eq!(usage.energy_joules, 3.0);
    }
}

#[test]
fn a_process_gone_counts_for_nothing() {
    let pid = gone();
    assert!(account(pid).is_none());
    assert_eq!(name_of(pid), None);
    let usage = Watched::new(pid, HashSet::new()).usage();
    assert_eq!(usage.footprint, 0);
    assert_eq!(usage.wakeups, 0);
    assert_eq!(usage.processes, 0);
    assert!(usage.cpu_seconds == 0.0 && usage.energy_joules == 0.0);
    assert!(usage.performance_seconds == 0.0);
}

#[test]
fn decoders_are_the_processes_named_so() {
    assert!(name_of(this()).is_some_and(|name| name.starts_with("test_screen_bench")));
    let decoders = decoders();
    assert!(!decoders.contains(&this()));
    for decoder in decoders {
        assert_eq!(name_of(decoder).as_deref(), Some(DECODER));
    }
}

#[test]
fn a_decoder_counts_only_if_started_for_the_player() {
    let watched = Watched {
        pid: 500,
        responsible: 400,
        before: HashSet::from([700]),
    };
    // Held to the player, or to whom the player's held to.
    assert!(ours(600, 500, &watched));
    assert!(ours(600, 400, &watched));
    // Running before it started, another app's, or held to none.
    assert!(!ours(700, 500, &watched));
    assert!(!ours(600, 300, &watched));
    assert!(!ours(600, 0, &watched));
    assert!(!ours(600, -1, &watched));
}

#[test]
fn whom_a_process_is_held_to_is_another_running_or_itself() {
    let responsible = responsible_for(this());
    assert!(responsible > 0);
    assert!(name_of(responsible).is_some());
}

#[test]
fn host_time_units_are_seconds_on_the_host_clock() {
    // SAFETY: a plain read of the host clock, in its units.
    let units =
        unsafe { CMClock::convert_host_time_to_system_units(CMClock::host_time_clock().time()) };
    assert!((seconds(units) - now()).abs() < 0.01);
    assert_eq!(seconds(0), 0.0);
}

#[test]
fn an_account_is_as_big_as_the_kernels() {
    assert_eq!(size_of::<Account>(), 464);
}
