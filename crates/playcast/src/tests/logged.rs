use std::io::{self, Write};

use super::*;

fn line(text: &str) -> Line {
    Line {
        at: Duration::from_millis(1500),
        level: Level::Info,
        target: "PlayCast::loader".into(),
        text: text.to_owned().into(),
    }
}

fn texts(logged: &Logged) -> Vec<String> {
    let (_, lines) = logged.since(u64::MAX).unwrap();
    lines.iter().map(|line| line.text.to_string()).collect()
}

#[test]
fn lines_are_kept_the_newest_last() {
    let logged = Logged::default();
    logged.push(line("first"));
    logged.push(line("second"));
    assert_eq!(texts(&logged), ["first", "second"]);
}

#[test]
fn past_the_most_kept_the_oldest_go() {
    let logged = Logged::default();
    for at in 0..KEPT + 3 {
        logged.push(line(&at.to_string()));
    }
    let texts = texts(&logged);
    assert_eq!(texts.len(), KEPT);
    assert_eq!(texts[0], "3");
    assert_eq!(texts[KEPT - 1], (KEPT + 2).to_string());
}

/// The lines are given only once they've changed, and cleared, there are
/// none.
#[test]
fn lines_are_given_as_they_change() {
    let logged = Logged::default();
    let (none, lines) = logged.since(u64::MAX).unwrap();
    assert!(lines.is_empty());
    assert_eq!(logged.since(none), None);
    logged.push(line("first"));
    let (one, lines) = logged.since(none).unwrap();
    assert_eq!(lines, [line("first")]);
    assert_eq!(logged.since(one), None);
    logged.clear();
    let (cleared, lines) = logged.since(one).unwrap();
    assert!(lines.is_empty());
    assert_eq!(logged.since(cleared), None);
}

#[test]
fn what_watches_is_told_of_each_change() {
    let logged = Logged::default();
    logged.push(line("unwatched"));
    let (nudge, mut nudged) = mpsc::unbounded();
    logged.watch(nudge);
    logged.push(line("first"));
    logged.clear();
    assert_eq!(nudged.try_recv(), Ok(()));
    assert_eq!(nudged.try_recv(), Ok(()));
    assert!(nudged.try_recv().is_err(), "told once each");
}

#[test]
fn a_line_is_copied_as_it_was_logged() {
    let mut said = line("fetched\nmain.m3u8");
    assert_eq!(
        said.to_text(),
        "    1.500 INFO  PlayCast::loader: fetched\nmain.m3u8"
    );
    said.level = Level::Error;
    said.at = Duration::from_secs(1234);
    assert_eq!(
        said.to_text(),
        " 1234.000 ERROR PlayCast::loader: fetched\nmain.m3u8"
    );
}

/// What env_logger writes, shared with a test.
#[derive(Clone, Default)]
struct Written(Arc<Mutex<Vec<u8>>>);

impl Write for Written {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        lock(&self.0).extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// What the filter lets through is written and kept; what it doesn't is
/// neither.
#[test]
fn the_tee_keeps_what_it_writes() {
    let written = Written::default();
    let logger = env_logger::Builder::new()
        .parse_filters("shown=info")
        .target(env_logger::Target::Pipe(Box::new(written.clone())))
        .build();
    let logged = Arc::new(Logged::default());
    let tee = Tee::new(logger, Arc::clone(&logged), Instant::now());
    let log = |target: &str, level: Level, text: &str| {
        tee.log(
            &Record::builder()
                .target(target)
                .level(level)
                .args(format_args!("{text}"))
                .build(),
        );
    };
    log("shown", Level::Warn, "a warning");
    log("shown", Level::Debug, "a detail");
    log("hidden", Level::Error, "an error elsewhere");
    let (_, lines) = logged.since(u64::MAX).unwrap();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0].level, Level::Warn);
    assert_eq!(lines[0].target, "shown");
    assert_eq!(lines[0].text, "a warning");
    let written = String::from_utf8(lock(&written.0).clone()).unwrap();
    assert!(written.contains("a warning"), "{written}");
    assert!(!written.contains("a detail"), "{written}");
    assert!(!written.contains("elsewhere"), "{written}");
    assert!(
        tee.enabled(
            &Metadata::builder()
                .target("shown")
                .level(Level::Info)
                .build()
        )
    );
    assert!(
        !tee.enabled(
            &Metadata::builder()
                .target("hidden")
                .level(Level::Error)
                .build()
        )
    );
}
