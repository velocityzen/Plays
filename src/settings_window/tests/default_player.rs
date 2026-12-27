use file_types::format_of;

use super::*;

fn opener(extension: &str, plays: bool) -> Opener {
    Opener {
        format: format_of(extension).unwrap(),
        app: (!plays).then(|| "VLC".to_owned()),
        plays,
    }
}

/// Read: Matroska and MP3 open in VLC, MPEG-4 in Plays.
fn read() -> State {
    let mut state = State::default();
    assert!(state.start_reading());
    assert!(!state.start_reading(), "being read");
    state.read(Ok(vec![
        opener("mkv", false),
        opener("mp4", true),
        opener("mp3", false),
    ]));
    assert!(!state.start_reading(), "read");
    state
}

fn openers(state: &State) -> &[Opener] {
    match &state.openers {
        Some(Ok(openers)) => openers,
        _ => panic!("read"),
    }
}

#[test]
fn a_kinds_formats_are_picked_all_at_once_or_each_on_its_own() {
    let mut state = read();
    let video = State::of_kind(openers(&state), Kind::Video);
    let names: Vec<&str> = video
        .iter()
        .map(|opener| opener.format.extension())
        .collect();
    assert_eq!(names, ["mkv", "mp4"]);
    let others = State::others(&video);
    assert_eq!(others, ["mkv"], "Plays opens MPEG-4 already");
    assert!(!state.all_picked(&others));
    assert!(state.is_on(video[1]), "Plays opens it");
    assert!(!state.is_on(video[0]));

    state.pick(&others, true);
    assert!(state.all_picked(&others));
    let video = State::of_kind(openers(&state), Kind::Video);
    assert!(state.is_on(video[0]));
    state.pick(&["mkv"], false);
    assert!(!state.all_picked(&["mkv"]));
    assert!(state.all_picked(&[]), "none counts as all");
}

#[test]
fn the_button_counts_what_is_picked_and_waits_for_something_to_ask() {
    let mut state = read();
    assert_eq!(state.label(), "Use Plays");
    assert!(!state.can_ask(false), "nothing picked");
    state.pick(&["mkv", "mp3"], true);
    assert_eq!(state.label(), "Use Plays for 2");
    assert!(state.can_ask(false));
    assert!(!state.can_ask(true), "Plays can't be the default here");
    assert!(state.locked(true));
    assert!(!state.locked(false));
}

#[test]
fn asking_takes_the_formats_picked_once_and_says_what_it_came_to() {
    let mut state = read();
    assert_eq!(state.ask(), None, "nothing picked");
    state.pick(&["mp3", "mkv"], true);
    let asked: Vec<&str> = state
        .ask()
        .unwrap()
        .iter()
        .map(|format| format.extension())
        .collect();
    assert_eq!(asked, ["mkv", "mp3"], "in the order they're listed");
    assert!(state.asking && state.locked(false));
    assert_eq!(state.ask(), None, "asking already");
    assert!(!state.can_ask(false));

    let made = Made {
        set: vec![format_of("mkv").unwrap(), format_of("mp3").unwrap()],
        not_set: Vec::new(),
    };
    state.asked(&made);
    assert!(!state.asking);
    assert_eq!(state.hint(None), made.summary());
    assert_eq!(state.label(), "Use Plays", "nothing picked after");
    assert!(state.start_reading(), "each format's app read again");
}

#[test]
fn the_hint_says_why_plays_cant_be_it_before_anything_else() {
    let mut state = read();
    assert_eq!(
        state.hint(Some("there's no desktop to ask")),
        "There's no desktop to ask"
    );
    state.pick(&["mkv"], true);
    state.ask();
    assert!(state.hint(None).contains("macOS") == cfg!(target_os = "macos"));
    assert!(!state.hint(None).is_empty());
}

#[test]
fn leaving_the_pane_forgets_what_was_picked_and_read() {
    let mut state = read();
    state.pick(&["mkv"], true);
    state.leave();
    assert_eq!(state.label(), "Use Plays");
    assert!(state.start_reading(), "read again when it shows");
}
