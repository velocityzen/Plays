use super::*;

#[test]
fn it_credits_ffmpeg_dav1d_gpui_by_the_zed_team_lua_and_dash_js_each_with_its_license() {
    let credits = built_with();
    let names: Vec<&str> = credits.iter().map(|entry| entry.name.as_ref()).collect();
    assert_eq!(
        names,
        ["FFmpeg", "dav1d", "GPUI", "Lua", "dash.js"],
        "and no crate besides"
    );
    for entry in &credits {
        assert!(!entry.texts.is_empty(), "{}'s license", entry.name);
        let links: Vec<&str> = entry.links.iter().map(|(label, _)| *label).collect();
        assert_eq!(links, ["Website", "Source code"], "{}", entry.name);
    }

    let [ffmpeg, dav1d, gpui, lua, dash_js] = credits.as_slice() else {
        unreachable!()
    };
    assert_eq!(ffmpeg.version, ffmpeg_version(), "the one it runs with");
    assert_eq!(ffmpeg.license.as_ref(), ffmpeg::util::license());
    assert!(
        ffmpeg
            .note
            .as_ref()
            .is_some_and(|note| note.contains("unchanged"))
    );
    assert_eq!(
        ffmpeg.hint,
        Some("Opens and decodes files and streams.".into())
    );
    assert_eq!(dav1d.hint, Some("Decodes AV1 video, in FFmpeg.".into()));
    assert!(dav1d.note.is_none() && gpui.note.is_none());
    assert!(
        gpui.hint
            .as_ref()
            .is_some_and(|hint| hint.contains("Zed team")),
        "{:?}",
        gpui.hint
    );
    assert!(
        gpui.texts
            .iter()
            .any(|text| text.contains("Zed Industries"))
    );
    assert_eq!(gpui.license.as_ref(), "Apache-2.0");
    assert_eq!(
        (lua.license.as_ref(), lua.hint.as_ref().map(AsRef::as_ref)),
        ("MIT", Some("Runs the scripts plays do runs."))
    );
    assert!(
        lua.texts
            .iter()
            .any(|text| text.contains("Lua.org, PUC-Rio"))
    );
    assert_eq!(dash_js.license.as_ref(), "BSD-3-Clause");
    assert!(
        dash_js
            .hint
            .as_ref()
            .is_some_and(|hint| hint.contains("version of a stream"))
    );
    assert!(
        dash_js
            .texts
            .iter()
            .any(|text| text.contains("Dash Industry Forum"))
    );

    let plays = license();
    assert_eq!(plays.license.as_ref(), env!("CARGO_PKG_LICENSE"));
    assert_eq!(plays.texts, [SharedString::from(LICENSE)]);
    assert!(
        LICENSE.contains("\nCopyright (c) 2026 2dubs LLC\n"),
        "Plays' copyright holder"
    );
}

#[test]
fn ffmpeg_is_credited_as_it_runs_whatever_it_was_built_with() {
    let another: &'static Credit = Box::leak(Box::new(Credit {
        name: "FFmpeg".into(),
        version: "1.0".into(),
        license: "GPL-3.0-or-later".into(),
        url: "https://ffmpeg.org".into(),
        source: "https://ffmpeg.org/releases/ffmpeg-1.0.tar.xz".into(),
        texts: Vec::new(),
    }));
    let entry = credit(another, &[]);
    assert_eq!(entry.version, ffmpeg_version());
    assert_ne!(entry.version.as_ref(), "1.0");
    assert_eq!(entry.license.as_ref(), ffmpeg::util::license());
}

#[test]
fn where_updating_is_is_said_with_what_comes_next() {
    let found = Found {
        version: updater::Version::new(9, 0, 0),
        releases: Vec::new(),
        size: 12_345_678,
    };
    let version = updates::version();
    let says = |state: State| said(&state);
    assert_eq!(
        says(State::Off(
            "this build of Plays doesn't update itself".into()
        )),
        (
            "Plays doesn't update itself here".into(),
            Some("This build of Plays doesn't update itself".into())
        )
    );
    assert_eq!(
        says(State::UpToDate),
        (format!("Plays {version} is up to date"), None)
    );
    assert_eq!(
        says(State::Downloading {
            found: found.clone(),
            done: 2_500_000
        }),
        (
            "Downloading Plays 9.0.0…".into(),
            Some("2.5 MB of 12.3 MB".into())
        )
    );
    assert_eq!(
        says(State::Ready(found.clone())).0,
        "Plays 9.0.0 is ready to install"
    );
    assert_eq!(says(State::Installed(found)).0, "Plays 9.0.0 is installed");
    assert_eq!(
        says(State::Failed(
            "can't update: the feed is out of date".into()
        )),
        (
            "Plays couldn't update".into(),
            Some("Can't update: the feed is out of date".into())
        )
    );
}

#[gpui::test]
fn space_or_return_on_a_credit_opens_and_closes_it(cx: &mut gpui::TestAppContext) {
    use crate::testing::{self, click, open_settings, press, shows, tab_to};
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    click(&mut settings, "pane-About");
    tab_to(&mut settings, "credit-plays");
    press(&mut settings, "enter");
    assert!(shows(&mut settings, "credit-texts"), "Return opens it");
    press(&mut settings, "space");
    assert!(!shows(&mut settings, "credit-texts"), "Space closes it");
}

#[gpui::test]
fn the_search_finds_plays_and_each_credit_by_what_it_says(cx: &mut gpui::TestAppContext) {
    use crate::testing::{self, click, open_settings, press, shows};
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    click(&mut settings, "pane-About");
    let mut search = |typed: &str| {
        press(&mut settings, "escape");
        press(&mut settings, "secondary-f");
        settings.simulate_input(typed);
        settings.run_until_parked();
        [
            "settings-repository",
            "credit-plays",
            "credit-library FFmpeg",
            "credit-library dav1d",
            "credit-library GPUI",
            "credit-library Lua",
        ]
        .into_iter()
        .filter(|&row| shows(&mut settings, row))
        .collect::<Vec<_>>()
    };
    assert_eq!(
        search("many videos"),
        ["settings-repository"],
        "Plays, by what it is"
    );
    assert_eq!(
        search("decodes AV1"),
        ["credit-library dav1d"],
        "by its hint"
    );
    assert_eq!(search("lua 5"), ["credit-library Lua"], "by its version");
    assert_eq!(
        search("MIT"),
        ["credit-plays", "credit-library Lua"],
        "by its license"
    );
}

#[test]
fn release_notes_are_parsed_once_and_anew_when_they_change() {
    let text = "Faster **seeking**.\n\n- one\n- two";
    let first = notes(text);
    assert!(std::rc::Rc::ptr_eq(&first, &notes(text)), "parsed once");
    assert_eq!(*first, markdown::parse(text));
    let other = "Fixed *crashes*.";
    let changed = notes(other);
    assert!(!std::rc::Rc::ptr_eq(&first, &changed));
    assert_eq!(*changed, markdown::parse(other), "not the first's");
}
