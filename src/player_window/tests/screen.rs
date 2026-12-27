use super::*;

const FILM: Shows = Shows::Video(24.0);
const TV: Shows = Shows::Video(25.0);
const SOUND: Shows = Shows::Nothing;

/// The only video counts, playing or not, whatever else is open.
#[test]
fn the_only_video_counts() {
    assert_eq!(that_counts([(FILM, true)]), FILM);
    assert_eq!(that_counts([(FILM, false)]), FILM);
    assert_eq!(that_counts([(SOUND, true), (FILM, false)]), FILM);
    assert_eq!(that_counts([(Shows::Unknown, false)]), Shows::Unknown);
}

/// Of several videos, the one that plays counts. While all are paused, the
/// screen waits as it is; while several play, no rate fits them all.
#[test]
fn of_several_videos_the_only_one_playing_counts() {
    assert_eq!(that_counts([(FILM, false), (TV, true)]), TV);
    assert_eq!(that_counts([(FILM, false), (TV, false)]), Shows::Unknown);
    assert_eq!(that_counts([(FILM, true), (TV, true)]), Shows::Nothing);
    assert_eq!(that_counts([(FILM, true), (FILM, true)]), Shows::Nothing);
}

#[test]
fn a_window_without_video_leaves_the_screen_its_own_rate() {
    assert_eq!(that_counts([]), Shows::Nothing);
    assert_eq!(that_counts([(SOUND, true)]), Shows::Nothing);
    assert_eq!(that_counts([(SOUND, true), (SOUND, true)]), Shows::Nothing);
}
