use super::*;

/// A track of `kind` in `language`, with sound in the format `format`.
fn track(index: usize, kind: TrackKind, language: Option<&str>, format: &str) -> Track {
    let mut track = Track::ttml(language.map(str::to_owned));
    track.index = index;
    track.kind = kind;
    track.codec = if kind == TrackKind::Audio {
        "ac3"
    } else {
        "subrip"
    }
    .into();
    track.format = (kind == TrackKind::Audio).then(|| format.to_owned());
    track
}

/// A file with two sounds and two subtitle tracks. The first sound plays, and
/// no subtitles show.
fn film() -> MediaInfo {
    MediaInfo {
        tracks: vec![
            track(1, TrackKind::Audio, Some("eng"), "5.1"),
            track(2, TrackKind::Audio, Some("fre"), "Stereo"),
            track(3, TrackKind::Subtitle, Some("eng"), ""),
            track(4, TrackKind::Subtitle, None, ""),
        ],
        audio_track: Some(1),
        ..MediaInfo::default()
    }
}

/// The titles of `items`, with a star on the present choice.
fn titles(items: &[Item]) -> Vec<String> {
    let star = |item: &Item| if item.is_picked { "*" } else { "" };
    (items.iter())
        .map(|item| format!("{}{}", star(item), item.title))
        .collect()
}

#[test]
fn the_audio_menu_has_the_sounds_of_the_file() {
    let items = Menu::Audio.items(&film(), 1.0);
    assert_eq!(titles(&items), ["*English", "French"]);
    assert_eq!(items[1].pick, Pick::Audio(2));
}

#[test]
fn the_subtitle_menu_starts_with_off() {
    let mut film = film();
    let items = Menu::Subtitles.items(&film, 1.0);
    assert_eq!(titles(&items), ["*Off", "English", "Track 2"]);
    assert_eq!(items[0].pick, Pick::Subtitles(None));
    assert_eq!(items[2].pick, Pick::Subtitles(Some(4)));

    film.subtitle_track = Some(3);
    let items = Menu::Subtitles.items(&film, 1.0);
    assert_eq!(titles(&items), ["Off", "*English", "Track 2"]);
}

#[test]
fn tracks_with_the_same_name_have_their_format() {
    let mut film = film();
    (film.tracks).push(track(5, TrackKind::Audio, Some("eng"), "Stereo"));
    let items = Menu::Audio.items(&film, 1.0);
    assert_eq!(
        titles(&items),
        ["*English (AC-3 · 5.1)", "French", "English (AC-3 · Stereo)"]
    );
}

#[test]
fn the_speed_menu_has_the_speeds_of_plays() {
    let items = Menu::Speed.items(&film(), 1.5);
    assert_eq!(items.len(), SPEEDS.len());
    assert!(titles(&items).contains(&"*1.5×".to_owned()));
    assert_eq!(items.iter().filter(|item| item.is_picked).count(), 1);
    // A speed that is not in the menu.
    let items = Menu::Speed.items(&film(), 1.1);
    assert!(items.iter().all(|item| !item.is_picked));
}

#[test]
fn a_menu_without_a_choice_is_not_offered() {
    let mut film = film();
    assert!(Menu::ALL.iter().all(|menu| menu.is_offered(&film)));
    film.tracks.retain(|track| track.index == 1);
    let offered: Vec<_> = (Menu::ALL.into_iter())
        .filter(|menu| menu.is_offered(&film))
        .collect();
    assert_eq!(offered, [Menu::Speed]);
}
