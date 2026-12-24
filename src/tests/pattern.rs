use super::*;

fn song() -> Tags {
    let said = |text: &str| Some(text.to_owned());
    Tags {
        title: said("Teardrop"),
        artist: said("Massive Attack"),
        album: said("Mezzanine"),
        album_artist: said("Various Artists"),
        track: Some(3),
        disc: Some(1),
        year: Some(1998),
    }
}

/// `clip.mp4`'s line by `pattern`, its tags saying `tags`.
fn line(pattern: &str, tags: &Tags) -> String {
    text(&Pattern::new(pattern).line(&Source::File("/media/clip.mp4".into()), tags))
}

#[test]
fn each_tag_stands_for_what_the_file_says() {
    for (pattern, says) in [
        ("{title}", "Teardrop"),
        ("{artist}", "Massive Attack"),
        ("{album}", "Mezzanine"),
        ("{album_artist}", "Various Artists"),
        ("{disc}", "1"),
        ("{track}", "03"),
        ("{year}", "1998"),
        ("{file}", "clip.mp4"),
        (
            "{disc}.{track} {artist} – {title} ({album}, {year}) [{file}]",
            "1.03 Massive Attack – Teardrop (Mezzanine, 1998) [clip.mp4]",
        ),
    ] {
        assert_eq!(line(pattern, &song()), says, "{pattern}");
    }
    assert_eq!(
        tags(),
        "{title}, {artist}, {album}, {album_artist}, {disc}, {track}, {year} and {file}"
    );
}

#[test]
fn a_file_with_no_title_is_titled_by_its_name() {
    let untitled = Tags {
        title: None,
        ..song()
    };
    assert_eq!(
        line("{artist} – {title}", &untitled),
        "Massive Attack – clip.mp4"
    );
    assert_eq!(
        line("{artist} – {title}", &Tags::titled("  \n ")),
        "clip.mp4"
    );
    let album_artist_alone = Tags {
        artist: None,
        ..song()
    };
    assert_eq!(line("{artist}", &album_artist_alone), "Various Artists");
}

#[test]
fn what_a_file_doesnt_say_is_left_out_with_the_text_before_it() {
    let pattern = "{disc}.{track} {artist} – {title}, {year}!";
    let without = |change: fn(&mut Tags)| {
        let mut tags = song();
        change(&mut tags);
        line(pattern, &tags)
    };
    assert_eq!(without(|_| ()), "1.03 Massive Attack – Teardrop, 1998!");
    assert_eq!(
        without(|tags| tags.disc = None),
        "03 Massive Attack – Teardrop, 1998!"
    );
    assert_eq!(
        without(|tags| tags.track = None),
        "1 Massive Attack – Teardrop, 1998!"
    );
    assert_eq!(
        without(|tags| tags.year = None),
        "1.03 Massive Attack – Teardrop"
    );
    assert_eq!(line(pattern, &Tags::default()), "clip.mp4");
    // The text it starts with goes with its first tag.
    assert_eq!(
        line("Track {track}: {title}", &song()),
        "Track 03: Teardrop"
    );
    assert_eq!(
        line("Track {track}: {title}", &Tags::titled("Teardrop")),
        "Teardrop"
    );
}

#[test]
fn brackets_go_with_all_thats_in_them() {
    let titled = Tags::titled("Teardrop");
    let dated = Tags {
        year: Some(1998),
        ..titled.clone()
    };
    let pattern = "{title} ({album}, {year}) {artist}";
    assert_eq!(
        line(pattern, &song()),
        "Teardrop (Mezzanine, 1998) Massive Attack"
    );
    assert_eq!(line(pattern, &dated), "Teardrop (1998)");
    assert_eq!(line(pattern, &titled), "Teardrop");
    // In one another, and first.
    let pattern = "[{artist} ({year})] {title}";
    assert_eq!(line(pattern, &song()), "[Massive Attack (1998)] Teardrop");
    assert_eq!(line(pattern, &dated), "[(1998)] Teardrop");
    assert_eq!(line(pattern, &titled), "Teardrop");
}

#[test]
fn what_is_no_tag_and_a_bracket_alone_are_text() {
    for (pattern, says) in [
        ("{title} {name}", "Teardrop {name}"),
        ("{name} {title}", "{name} Teardrop"),
        ("{Title} {title}", "{Title} Teardrop"),
        ("{{title}}", "{Teardrop}"),
        ("{title", "clip.mp4"),
        (":( {title} :)", ":( Teardrop :)"),
        ("{title} (live) {year}", "Teardrop (live) 1998"),
        ("({title}] {year}", "(Teardrop] 1998"),
        ("({title} [{year})", "(Teardrop [1998)"),
    ] {
        assert_eq!(line(pattern, &song()), says, "{pattern}");
    }
}

#[test]
fn a_pattern_that_says_nothing_shows_the_files_name() {
    for pattern in ["", "   ", "Songs", "()"] {
        assert_eq!(line(pattern, &song()), "clip.mp4", "{pattern:?}");
    }
    assert_eq!(line("{artist} · {year}", &Tags::default()), "clip.mp4");
    let stream = Source::Url("https://user:secret@example.com/live.m3u8?key=1".into());
    let shown = Pattern::new("{artist}").line(&stream, &Tags::default());
    assert_eq!(text(&shown), stream.name());
}

#[test]
fn only_what_names_the_file_isnt_more_of_it() {
    let runs = |pattern: &str| {
        let line = Pattern::new(pattern).line(&Source::File("a.mp3".into()), &song());
        let named: Vec<String> = line
            .into_iter()
            .filter(|run| run.names)
            .map(|run| run.text)
            .collect();
        named
    };
    assert_eq!(runs("{artist} – {title} ({year})"), ["Teardrop"]);
    assert_eq!(runs("{track} {file}"), ["a.mp3"]);
    // None of it is less than the rest, with no name among it.
    assert_eq!(runs("{artist} {year}"), ["Massive Attack", " ", "1998"]);
}

#[test]
fn a_tag_shows_in_one_line() {
    let odd = Tags {
        title: Some("Tear\r\n\tdrop\u{0} \u{202e}live".into()),
        artist: Some("a".repeat(10_000)),
        ..Tags::default()
    };
    let shown = line("{title} {artist}", &odd);
    assert!(shown.starts_with("Tear drop live aaa"), "{shown:?}");
    assert_eq!(shown.chars().count(), "Tear drop live ".len() + MOST_SHOWN);
}

#[test]
fn a_pattern_is_fitted_to_what_settings_keep() {
    assert_eq!(fitted("{title}\n\u{0}{artist}"), "{title}{artist}");
    assert_eq!(fitted("  {title} "), "  {title} ", "its spaces its own");
    let long = "é".repeat(MOST_IN_A_PATTERN + 1);
    assert_eq!(fitted(&long).chars().count(), MOST_IN_A_PATTERN);
}

#[test]
fn only_a_pattern_with_tags_has_files_read() {
    for (pattern, reads) in [
        ("{file}", false),
        ("", false),
        ("Songs", false),
        ("[{file}]", false),
        ("{title}", true),
        ("{file} ({year})", true),
        ("{file} [({year})]", true),
    ] {
        assert_eq!(Pattern::new(pattern).reads_tags(), reads, "{pattern:?}");
    }
}
