use super::*;

fn file(name: &str) -> Source {
    Source::File(PathBuf::from("/media").join(name))
}

fn of(names: &[&str]) -> Around {
    Around::new(names.iter().map(|name| file(name)).collect())
}

/// A folder of three episodes, listed, `Show 2.mkv` playing.
fn listed_folder(around: &mut Around) {
    let path = |name: &str| PathBuf::from("/tv").join(name);
    around.set_neighbors(Neighbors {
        previous: Some(path("Show 1.mkv")),
        next: Some(path("Show 3.mkv")),
        next_episode: Some(path("Show 3.mkv")),
        all: ["Show 1.mkv", "Show 2.mkv", "Show 3.mkv"]
            .map(path)
            .to_vec(),
    });
}

#[test]
fn a_playlist_is_kept_while_it_says_more_than_the_file_alone() {
    assert!(!of(&[]).has_playlist());
    assert!(!of(&["a.mkv"]).has_playlist(), "the file alone");
    let mut around = of(&["a.mkv", "b.mkv", "c.mkv"]);
    assert_eq!(around.state(), (0, Some(Place::In(0))));
    // One taken out, two say more than the one playing.
    assert!(around.edit(&file("a.mkv"), |playlist| playlist.remove(&[2])));
    assert_eq!(
        around.sources_or(&file("a.mkv")),
        [file("a.mkv"), file("b.mkv")]
    );
    assert_eq!(around.state(), (1, Some(Place::In(0))));
    // Another, and the one playing says it all: there's none.
    assert!(around.edit(&file("a.mkv"), |playlist| playlist.remove(&[1])));
    assert!(!around.has_playlist());
    assert_eq!(around.state(), (2, None), "counted, gone");
    assert_eq!(around.sources_or(&file("a.mkv")), [file("a.mkv")]);
}

#[test]
fn an_edit_without_a_playlist_starts_one_from_the_file_playing() {
    let mut around = of(&[]);
    around.edit(&file("a.mkv"), |playlist| {
        playlist.insert(1, vec![file("b.mkv")]);
    });
    assert_eq!(
        around.sources_or(&file("a.mkv")),
        [file("a.mkv"), file("b.mkv")]
    );
    assert_eq!(around.state(), (1, Some(Place::In(0))));
    // An edit that changes nothing leaves none, but it's counted.
    let mut alone = of(&[]);
    assert!(!alone.edit(&file("a.mkv"), |playlist| playlist.remove(&[5])));
    assert!(!alone.has_playlist());
    assert_eq!(alone.state(), (1, None));
}

#[test]
fn a_file_its_playlist_has_plays_on_from_there_and_one_it_hasnt_ends_it() {
    let mut around = of(&["a.mkv", "b.mkv", "c.mkv"]);
    around.go_to(&file("c.mkv"));
    assert_eq!(around.state(), (0, Some(Place::In(2))));
    assert!(around.has_beside(-1) && !around.has_beside(1));
    around.go_to(&file("elsewhere.mkv"));
    assert!(!around.has_playlist());
    assert_eq!(
        around.sources_or(&file("elsewhere.mkv")),
        [file("elsewhere.mkv")]
    );
}

#[test]
fn a_playlist_ended_is_gone_even_for_a_file_it_has() {
    let mut around = of(&["a.mkv", "b.mkv"]);
    around.end_playlist();
    assert!(!around.has_playlist());
    assert_eq!(around.state(), (0, None));
    around.go_to(&file("b.mkv"));
    assert_eq!(around.sources_or(&file("b.mkv")), [file("b.mkv")]);
    assert!(!around.has_beside(-1), "no file before it once ended");

    let mut alone = of(&[]);
    alone.end_playlist();
    assert!(!alone.has_playlist(), "one it hasn't stays without one");
}

#[test]
fn steps_through_its_playlist_rather_than_its_folder() {
    let mut around = of(&["a.mkv", "b.mkv"]);
    listed_folder(&mut around);
    assert_eq!(around.step(-1), Step::PastPlaylist);
    assert_eq!(around.next(), Some(file("b.mkv")), "looking doesn't move");
    assert_eq!(around.state(), (0, Some(Place::In(0))));
    assert_eq!(around.step(1), Step::InPlaylist(file("b.mkv")));
    assert_eq!(around.state(), (0, Some(Place::In(1))));
    assert_eq!(around.step(1), Step::PastPlaylist);
    assert_eq!(around.play_on(), None, "nothing after the last");
}

#[test]
fn without_a_playlist_steps_through_its_folder_once_listed() {
    let mut around = of(&[]);
    assert_eq!(around.step(1), Step::Listing);
    assert!(!around.has_beside(1) && around.folder_files().is_none());
    listed_folder(&mut around);
    assert_eq!(
        around.step(-1),
        Step::InFolder(PathBuf::from("/tv/Show 1.mkv"))
    );
    assert_eq!(
        around.step(1),
        Step::InFolder(PathBuf::from("/tv/Show 3.mkv"))
    );
    let next = Some(Source::File(PathBuf::from("/tv/Show 3.mkv")));
    assert_eq!(around.next(), next);
    assert_eq!(around.play_on(), next);
    assert_eq!(around.folder_files().map(<[PathBuf]>::len), Some(3));
}

#[test]
fn a_folder_listed_again_is_forgotten_till_it_is_and_past_its_end_is_nothing() {
    let mut around = of(&[]);
    listed_folder(&mut around);
    around.list_folder(Task::ready(()));
    assert_eq!(
        around.step(1),
        Step::Listing,
        "nothing of the folder before"
    );
    assert!(around.folder_files().is_none());
    around.set_neighbors(Neighbors {
        all: vec![PathBuf::from("/tv/Alone.mkv")],
        ..Neighbors::default()
    });
    assert_eq!(around.step(-1), Step::PastFolder);
    assert_eq!(around.step(1), Step::PastFolder);
    assert!(!around.has_beside(-1) && !around.has_beside(1));
}

#[test]
fn going_on_called_off_is_called_off_for_one_file() {
    let mut around = of(&["a.mkv", "b.mkv"]);
    assert!(!around.stays());
    around.stay();
    assert!(around.stays());
    around.reset_stay();
    assert!(!around.stays(), "not for the next file");
}

/// What the API lists is listed again only once it changes, as each look
/// for events asks for it: an edit, the one playing, another file where it
/// has no playlist.
#[test]
fn its_listed_for_the_api_again_only_once_it_changes() {
    let made = std::cell::Cell::new(0);
    let listing = |around: &Around, playing: &str| {
        let number = around.listing(&file(playing), || {
            made.set(made.get() + 1);
            made.get().into()
        });
        // Asked again, the same.
        let again = around.listing(&file(playing), || panic!("listed again"));
        assert!(Arc::ptr_eq(&number, &again));
        number.as_u64().expect("its number")
    };
    let mut around = of(&["a.mkv", "b.mkv", "c.mkv"]);
    assert_eq!(listing(&around, "a.mkv"), 1);
    around.edit(&file("a.mkv"), |playlist| playlist.move_to(&[2], 1));
    assert_eq!(listing(&around, "a.mkv"), 2, "edited");
    around.step(1);
    assert_eq!(listing(&around, "c.mkv"), 3, "the next plays");
    around.end_playlist();
    assert_eq!(listing(&around, "c.mkv"), 4, "it alone");
    assert_eq!(listing(&around, "d.mkv"), 5, "another file");
}
