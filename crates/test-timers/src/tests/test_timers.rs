use std::path::Path;

use super::*;

/// The timers in `text`, each as its line and kind.
fn found(text: &str) -> Vec<(usize, Kind)> {
    timers(text)
        .into_iter()
        .map(|timer| (timer.line, timer.kind))
        .collect()
}

#[test]
fn each_way_of_waiting_on_the_clock_is_a_timer() {
    let text = "\
std::thread::sleep(Duration::from_millis(5));
tokio::time::sleep(wait).await;
assert!(start.elapsed() < Duration::from_secs(1));
let heard = heard.recv_timeout(Duration::from_secs(5));
stream.set_read_timeout(Some(WAIT)).unwrap();
while Instant::now() < deadline {
if deadline <= std::time::Instant::now() {
assert!(SystemTime::now() > written);
sleep(a); sleep(b);
";
    assert_eq!(
        found(text),
        [
            (1, Kind::Sleep),
            (2, Kind::Sleep),
            (3, Kind::Elapsed),
            (4, Kind::Timeout),
            (5, Kind::Timeout),
            (6, Kind::Deadline),
            (7, Kind::Deadline),
            (8, Kind::Deadline),
            (9, Kind::Sleep),
            (9, Kind::Sleep),
        ]
    );
}

#[test]
fn sleeping_till_a_time_waiting_till_one_and_the_clock_less_a_time_before_are_timers() {
    let text = "\
std::thread::sleep_until(deadline);
clock.sleep_until(start + WAIT);
let (state, _) = changed.wait_timeout_while(state, WAIT, |held| !*held).unwrap();
let heard = heard.recv_deadline(deadline);
assert!(Instant::now().duration_since(start) < LIMIT);
let took = Instant::now().saturating_duration_since(start);
assert!(Instant::now() - start < LIMIT);
let took = SystemTime::now().duration_since(written).unwrap();
";
    assert_eq!(
        found(text),
        [
            (1, Kind::Sleep),
            (2, Kind::Sleep),
            (3, Kind::Timeout),
            (4, Kind::Timeout),
            (5, Kind::Elapsed),
            (6, Kind::Elapsed),
            (7, Kind::Elapsed),
            (8, Kind::Elapsed),
        ]
    );
}

#[test]
fn the_clock_less_a_length_of_time_and_two_times_apart_arent_timers() {
    let text = "\
let then = Instant::now() - WAIT;
let ago = Instant::now() - Duration::from_secs(1);
let ago = Instant::now() - std::time::Duration::from_secs(1);
let apart = later.duration_since(earlier);
let took = self.now.saturating_duration_since(at);
fn sleep_until(&self, at: Instant) {}
testing::wait_until(cx, |cx| done(cx));
// clock.sleep_until(start + WAIT);
";
    assert_eq!(found(text), []);
}

#[test]
fn the_clock_read_once_to_step_from_and_what_only_names_a_timer_arent_timers() {
    let text = "\
// std::thread::sleep(Duration::from_millis(5));
/// Sleeps until `deadline`, as `Instant::now() < deadline` says.
let started = Instant::now(); // then thread::sleep(WAIT)
mixer.mix(&mut buffer, 0.0, Instant::now() + step);
let ago = |ms| Instant::now() - Duration::from_millis(ms);
fn at() -> Instant { Instant::now() }
let at = match next { Some(at) => at, None => Instant::now() };
fn sleep(&self, _: Duration) {}
fn a_subscription_lasts_whatever_its_timeout(tc: TestCase) {
assert_eq!(channel.tcp.write_timeout().unwrap(), Some(WRITE_TIMEOUT));
let url = \"http://example.com\"; // and sleep(1)
slow_sleep(shared);
";
    assert_eq!(found(text), []);
}

/// A wait given no time is none, as it goes on at once; one given a time
/// worked out from none, or none as well as a time, is one, as is one
/// whose time is on a line after it.
#[test]
fn a_wait_given_no_time_isnt_a_timer() {
    let text = "\
let guard = wait_timeout(&changed, lock(&mutex), Duration::ZERO);
let heard = heard.recv_timeout(std::time::Duration::ZERO);
let heard = heard.recv_timeout(Duration::ZERO.max(left));
let heard = heard.recv_timeout(Duration::from_millis(1));
let guard = wait_timeout(&changed, lock(&mutex, Duration::ZERO), left);
let guard = wait_timeout(&changed, guard,
    Duration::ZERO);
";
    assert_eq!(
        found(text),
        [
            (3, Kind::Timeout),
            (4, Kind::Timeout),
            (5, Kind::Timeout),
            (6, Kind::Timeout)
        ]
    );
}

#[test]
fn a_timer_written_in_a_string_or_a_comment_is_none() {
    let text = r##"
let script = "plays.sleep(1) plays.wait(1)";
let lua = r#"
    plays.sleep(2)
    print("stepped")
"#;
let bytes = b"sleep(3)"; let raw = br"sleep(4)";
/* sleep(5)
   /* recv_timeout(6) */ Instant::now() < deadline */
let quote = '"'; thread::sleep(WAIT);
let escaped = '\''; let lifetime: &'static str = "sleep(7)";
let url = "http://example.com"; // and sleep(8)
"##;
    assert_eq!(found(text), [(10, Kind::Sleep)]);
}

#[test]
fn a_string_left_open_or_a_comment_ends_with_the_file() {
    assert_eq!(found("let a = \"sleep(1)"), []);
    assert_eq!(found("let a = r#\"sleep(1)\""), []);
    assert_eq!(found("/* sleep(1)"), []);
    assert_eq!(found("let a = '\\"), []);
    assert_eq!(found("sleep(1); let a = '"), [(1, Kind::Sleep)]);
}

#[test]
fn what_is_blanked_keeps_the_place_of_the_rest() {
    let text = "a // é → b\nlet c = \"ü\n\"; 'ß' d";
    let code = blanked(text);
    assert_eq!(code.split_whitespace().collect::<String>(), "aletc=;d");
    assert_eq!(code.len(), text.len());
    for left in ["let c", "; ", " d"] {
        assert_eq!(code.find(left), text.find(left), "{left}");
    }
}

#[test]
fn code_after_a_string_or_a_character_is_read_again() {
    assert_eq!(found(r#"let a = "\""; sleep(1)"#), [(1, Kind::Sleep)]);
    assert_eq!(found(r#"let a = r"C:\"; sleep(1)"#), [(1, Kind::Sleep)]);
    assert_eq!(
        found(r##"let a = r#"a "b" c"#; sleep(1)"##),
        [(1, Kind::Sleep)]
    );
    assert_eq!(found("let a = '\\''; sleep(1)"), [(1, Kind::Sleep)]);
    assert_eq!(
        found("fn a<'a>(b: &'a str) { sleep(1) }"),
        [(1, Kind::Sleep)]
    );
    assert_eq!(found("/* a /* b */ c */ sleep(1)"), [(1, Kind::Sleep)]);
    assert_eq!(found("bar(\"x\"); sleep(1)"), [(1, Kind::Sleep)]);
}

#[test]
fn tests_code_is_in_tests_and_testing_folders_testing_and_fake_files() {
    for path in [
        "crates/media/src/tests/player.rs",
        "src/block/tests/block_view.rs",
        "crates/dlna/src/tests/dlna.rs",
        "src/testing/mod.rs",
        "crates/stream-server/src/testing.rs",
        "crates/dlna/src/fake.rs",
        "src/cast/fake.rs",
    ] {
        assert!(is_test_file(path), "{path}");
    }
    for path in [
        "crates/media/src/clock.rs",
        "crates/dlna/src/session.rs",
        "crates/media/src/tests/notes.txt",
        "src/app/smoke.rs",
        "crates/fakery/src/lib.rs",
    ] {
        assert!(!is_test_file(path), "{path}");
    }
}

/// Timers found at `lines` in `path`, each a sleep.
fn sleeps_in(path: &str, lines: &[usize]) -> (String, Vec<Timer>) {
    let timers = lines.iter().map(|&line| Timer {
        line,
        kind: Kind::Sleep,
    });
    (path.to_owned(), timers.collect())
}

#[test]
fn a_file_with_as_many_timers_as_it_lists_passes() {
    let found = BTreeMap::from([sleeps_in("src/a/tests/a.rs", &[3, 9])]);
    let allowed = BTreeMap::from([("src/a/tests/a.rs".to_owned(), 2)]);
    assert_eq!(problems(&found, &allowed), Vec::<String>::new());
    assert_eq!(
        problems(&BTreeMap::new(), &BTreeMap::new()),
        Vec::<String>::new()
    );
}

#[test]
fn a_file_that_gains_a_timer_fails_naming_each() {
    let found = BTreeMap::from([
        sleeps_in("src/a/tests/a.rs", &[3, 9, 12]),
        sleeps_in("src/b/tests/b.rs", &[40]),
    ]);
    let allowed = BTreeMap::from([("src/a/tests/a.rs".to_owned(), 2)]);
    assert_eq!(
        problems(&found, &allowed),
        [
            "src/a/tests/a.rs: 3 timers, where crates/test-timers/allowed allows 2: a test waits for a state, not for time\n  src/a/tests/a.rs:3: Sleep\n  src/a/tests/a.rs:9: Sleep\n  src/a/tests/a.rs:12: Sleep",
            "src/b/tests/b.rs: 1 timers, where crates/test-timers/allowed allows 0: a test waits for a state, not for time\n  src/b/tests/b.rs:40: Sleep",
        ]
    );
}

#[test]
fn a_file_that_loses_timers_fails_until_its_line_says_so() {
    let found = BTreeMap::from([sleeps_in("src/a/tests/a.rs", &[3])]);
    let allowed = BTreeMap::from([
        ("src/a/tests/a.rs".to_owned(), 2),
        ("src/b/tests/b.rs".to_owned(), 4),
    ]);
    assert_eq!(
        problems(&found, &allowed),
        [
            "src/a/tests/a.rs: 1 timers, where crates/test-timers/allowed allows 2: write 1",
            "src/b/tests/b.rs: no timers, where crates/test-timers/allowed allows 4: take its line out",
        ]
    );
}

#[test]
fn the_list_is_a_path_and_a_count_a_line() {
    let list = "# Comment\n\nsrc/a/tests/a.rs 2\ncrates/b/src/fake.rs 13\n";
    assert_eq!(
        LIST.allowed(list),
        Ok(BTreeMap::from([
            ("src/a/tests/a.rs".to_owned(), 2),
            ("crates/b/src/fake.rs".to_owned(), 13),
        ]))
    );
    assert_eq!(
        LIST.allowed("src/a/tests/a.rs 2\nsrc/b/tests/b.rs\n"),
        Err("crates/test-timers/allowed:2: not `path count`: src/b/tests/b.rs".to_owned())
    );
    assert_eq!(
        LIST.allowed("src/a/tests/a.rs two"),
        Err("crates/test-timers/allowed:1: not `path count`: src/a/tests/a.rs two".to_owned())
    );
}

#[test]
fn no_test_file_has_more_timers_than_listed_nor_fewer() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let found = scan(&root).unwrap();
    let allowed = LIST.allowed(include_str!("../../allowed")).unwrap();
    let problems = problems(&found, &allowed);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
