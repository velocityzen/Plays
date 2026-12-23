use super::*;

fn list(codes: &[&str]) -> Vec<String> {
    codes.iter().map(|&code| code.to_owned()).collect()
}

#[test]
fn a_language_moves_up_or_down_one() {
    let chosen = list(&["eng", "fre", "ger"]);
    assert_eq!(moved(&chosen, 1, 0), list(&["fre", "eng", "ger"]));
    assert_eq!(moved(&chosen, 1, 2), list(&["eng", "ger", "fre"]));
    assert_eq!(moved(&chosen, 0, 0), chosen, "the first stays");
    assert_eq!(moved(&chosen, 2, 2), chosen, "and the last");
}

#[test]
fn a_language_dragged_takes_the_place_it_is_dropped_on() {
    let chosen = list(&["eng", "fre", "ger", "jpn"]);
    assert_eq!(moved(&chosen, 3, 0), list(&["jpn", "eng", "fre", "ger"]));
    assert_eq!(moved(&chosen, 0, 3), list(&["fre", "ger", "jpn", "eng"]));
    assert_eq!(moved(&chosen, 1, 2), list(&["eng", "ger", "fre", "jpn"]));
}

/// The names of the languages `query` finds, none chosen.
fn found(query: &str) -> Vec<&'static str> {
    offered(&[], query)
        .into_iter()
        .map(|(_, name)| name)
        .collect()
}

#[test]
fn the_menu_finds_languages_by_name_or_code_those_starting_with_it_first() {
    assert_eq!(
        offered(&[], "").len(),
        languages().len(),
        "all, for nothing"
    );
    assert_eq!(found("ger"), ["German"]);
    assert_eq!(found("de"), ["German"], "by any of its codes");
    assert_eq!(found("fr"), ["French", "Afrikaans"], "then within names");
    assert_eq!(found("  ARA "), ["Arabic", "Gujarati", "Marathi"]);
    assert_eq!(
        found("nor"),
        ["Norwegian", "Norwegian Bokmål", "Norwegian Nynorsk"]
    );
    let within = found("ian");
    assert!(within.len() > 10 && within.iter().all(|name| name.contains("ian")));
    assert!(within.is_sorted(), "A to Z");
    assert!(found("xyz").is_empty());

    let names = offered(&list(&["ara"]), "ara");
    assert_eq!(
        names,
        [("guj", "Gujarati"), ("mar", "Marathi")],
        "not chosen"
    );
}

#[test]
fn up_and_down_move_one_place_and_stop_at_the_ends() {
    let chosen = list(&["eng", "fre", "ger"]);
    assert_eq!(up(&chosen, 1), list(&["fre", "eng", "ger"]));
    assert_eq!(down(&chosen, 1), list(&["eng", "ger", "fre"]));
    assert_eq!(up(&chosen, 0), chosen, "the first stays");
    assert_eq!(down(&chosen, 2), chosen, "and the last");
}

#[test]
fn one_taken_off_leaves_the_rest_in_order_and_one_added_goes_last() {
    let chosen = list(&["eng", "fre", "ger"]);
    assert_eq!(removed(&chosen, 1), list(&["eng", "ger"]));
    assert_eq!(removed(&list(&["eng"]), 0), list(&[]));
    assert_eq!(added(&chosen, "jpn"), list(&["eng", "fre", "ger", "jpn"]));
}

#[test]
fn each_list_is_its_own_setting() {
    let mut settings = Settings::default();
    settings.languages.audio = list(&["jpn"]);
    settings.languages.subtitles = list(&["eng", "fre"]);
    assert_eq!(List::Audio.of(&settings), ["jpn"]);
    assert_eq!(List::Subtitles.of(&settings), ["eng", "fre"]);
    assert_ne!(List::Audio.field().key, List::Subtitles.field().key);
    assert_ne!(List::Audio.id(), List::Subtitles.id());
}
