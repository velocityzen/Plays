use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;

use super::*;
use crate::palette::lookup::tests::{Told, listed, window};

#[test]
fn go_to_reads_a_time_as_the_command_line_does() {
    let seek = api::find("block.playback.seek").unwrap();
    let time = seek.args.iter().find(|arg| arg.name == "time").unwrap();
    let (_, read) = typed(seek, time, &Map::new(), &Told::default()).unwrap();
    assert_eq!(read(" 1:02:03.5 "), Ok(json!(3723.5)));
    assert_eq!(read("90"), Ok(json!(90.0)));
    for typed in ["+5", "-5", "+1:+30", "1e3", ".5", "1:60"] {
        assert!(read(typed).is_err(), "{typed:?}");
    }
}

fn arg(kind: Kind, required: bool) -> &'static Arg {
    Box::leak(Box::new(if required {
        Arg::required("level", kind, "How loud, from 0 to 100.")
    } else {
        Arg::optional("level", kind, "How loud, from 0 to 100.")
    }))
}

#[test]
fn what_is_typed_is_read_as_its_kind_says_and_checked() {
    let number = arg(
        Kind::Number {
            min: 0.0,
            max: Some(100.0),
        },
        true,
    );
    assert_eq!(read_typed(number, " 50 "), Ok(json!(50.0)));
    assert_eq!(
        read_typed(number, "150"),
        Err("Level is at most 100".to_owned())
    );
    assert_eq!(read_typed(number, "loud"), Err("Type a number".to_owned()));
    assert_eq!(
        read_typed(number, ""),
        Err("Type how loud, from 0 to 100".to_owned())
    );
    let whole = arg(Kind::Integer { min: 1 }, true);
    assert_eq!(read_typed(whole, "3"), Ok(json!(3)));
    assert_eq!(
        read_typed(whole, "0"),
        Err("Level is at least 1".to_owned())
    );
    assert_eq!(
        read_typed(whole, "2.5"),
        Err("Type a whole number".to_owned())
    );
    assert_eq!(
        read_typed(arg(Kind::Text, true), "Movies"),
        Ok(json!("Movies"))
    );
    assert_eq!(
        read_typed(arg(Kind::Texts, true), "/a b"),
        Ok(json!(["/a b"]))
    );
    let places = arg(Kind::Integers { min: 1 }, true);
    assert_eq!(read_typed(places, "2, 5 7"), Ok(json!([2, 5, 7])));
    assert_eq!(
        read_typed(places, "2, five"),
        Err("Type whole numbers, such as 2, 5".to_owned())
    );
    assert_eq!(
        read_typed(places, "0"),
        Err("Level has each at least 1".to_owned())
    );
    let panels = arg(Kind::Choices(|| vec!["bars", "notes"]), true);
    assert_eq!(
        read_typed(panels, "notes, bars"),
        Ok(json!(["notes", "bars"]))
    );
    assert_eq!(
        read_typed(panels, "notes bars"),
        Ok(json!(["notes", "bars"]))
    );
    assert_eq!(
        read_typed(panels, "reel"),
        Err("Level is a list of any of bars, notes, none too".to_owned())
    );
    let toggle = arg(Kind::Toggle, true);
    assert_eq!(read_typed(toggle, "Off"), Ok(json!(false)));
    assert_eq!(read_typed(toggle, "true"), Ok(json!(true)));
    assert_eq!(
        read_typed(toggle, "maybe"),
        Err("Type true or false".to_owned())
    );
    assert_eq!(read_typed(arg(Kind::Any, true), "0.5"), Ok(json!(0.5)));
    assert_eq!(read_typed(arg(Kind::Any, true), "dark"), Ok(json!("dark")));
}

#[gpui::test]
fn the_speeds_are_listed_as_the_menu_lists_them_the_one_playing_picked(
    cx: &mut gpui::TestAppContext,
) {
    use crate::palette::palette_view::tests::{aimed_at, open};
    use crate::testing;

    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip-subs.mkv"]);
    let block = window
        .read_with(&cx, |player_window, _| {
            player_window.all_blocks()[0].clone()
        })
        .unwrap();
    block.update(&mut cx, |view, cx| view.set_speed(1.5, cx));
    let here = aimed_at(window, &cx);
    let spec = api::find("block.playback.set_speed").unwrap();
    let asked = gpui::TestAppContext::update(&cx, |cx| {
        next(spec, &[], &Map::new(), &here, cx).map(|question| question.ask)
    });
    let Some(Ask::Choose(choices)) = asked else {
        panic!("set_speed asks from a list");
    };
    let labels: Vec<&str> = choices.iter().map(|choice| choice.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "0.25×", "0.5×", "0.75×", "1×", "1.25×", "1.5×", "1.75×", "2×", "3×", "4×"
        ]
    );
    let picked: Vec<&str> = choices
        .iter()
        .filter(|choice| choice.current)
        .map(|choice| choice.label.as_str())
        .collect();
    assert_eq!(picked, ["1.5×"]);
    assert_eq!(choices[1].args["speed"], json!(0.5));
}

fn choice(label: &str, detail: Option<&str>) -> Choice {
    Choice {
        label: label.to_owned(),
        detail: detail.map(str::to_owned),
        args: Map::new(),
        current: false,
    }
}

#[test]
fn choices_are_found_by_name_or_detail_best_first() {
    let choices = [
        choice("Track Two", Some("0:00")),
        choice("Two", Some("1:30")),
        choice("Three", None),
    ];
    let indices = |query: &str| -> Vec<usize> {
        order_choices(query, &choices)
            .into_iter()
            .map(|row| row.index)
            .collect()
    };
    assert_eq!(
        indices(""),
        [0, 1, 2],
        "all, as they are, with nothing typed"
    );
    assert_eq!(indices("two"), [1, 0], "side by side first");
    assert_eq!(indices("1:30"), [1], "by its detail");
    assert_eq!(
        order_choices("two", &choices)[0].offsets,
        [0, 1, 2],
        "the letters of its name found"
    );
    assert!(
        order_choices("1:30", &choices)[0].offsets.is_empty(),
        "none in its name"
    );
}

/// The choices of `question`, which is asked from a list.
fn chosen(question: Question) -> Vec<Choice> {
    match question.ask {
        Ask::Choose(choices) => choices,
        Ask::Type(_) => panic!("{} is typed", question.arg),
    }
}

fn labels(choices: &[Choice]) -> Vec<&str> {
    choices.iter().map(|choice| choice.label.as_str()).collect()
}

fn current(choices: &[Choice]) -> Vec<&str> {
    choices
        .iter()
        .filter(|choice| choice.current)
        .map(|choice| choice.label.as_str())
        .collect()
}

/// What's asked first for `command` on the window `w1`, given `args`.
fn first(command: &str, args: Value, told: &mut Told) -> Option<Question> {
    let args = args.as_object().cloned().unwrap_or_default();
    next(api::find(command).unwrap(), &[], &args, &window("w1"), told)
}

/// A track, numbered `number` and labeled `label`, as `block.inspect`
/// lists it.
fn track(number: u64, label: &str) -> Value {
    json!({
        "number": number,
        "label": label,
        "language": null,
        "title": null,
        "codec": "h264",
        "format": null,
        "default": number == 1,
        "forced": false,
        "hearing_impaired": false,
        "file": null,
    })
}

/// What `block.inspect` hands back for a block that plays one.mkv, with
/// its tracks `tracks` and those picked, `picked`.
fn inspected(tracks: Value, picked: Value) -> Value {
    json!({
        "id": "b1",
        "label": null,
        "title": "one.mkv",
        "file": "/m/one.mkv",
        "url": null,
        "playing": true,
        "opened": true,
        "error": null,
        "number": 1,
        "read": 1,
        "front": true,
        "floating": null,
        "window": "w1",
        "window_title": "one.mkv",
        "position": 0.0,
        "duration": 60.0,
        "frame_rate": 24.0,
        "ended": false,
        "buffering": false,
        "volume": 100.0,
        "muted": false,
        "speed": 1.0,
        "behind_live": null,
        "looping": false,
        "ab_loop": null,
        "tracks": tracks,
        "picked": picked,
        "forced_subtitles": false,
        "delays": {"audio": 0.0, "subtitles": 0.0},
        "effects": {
            "night_mode": false, "dialogue_boost": false, "same_loudness": false,
            "equalizer": {"on": false, "bands": media::Bands::FLAT},
            "skip_silence": false,
        },
        "subtitle_speed": null,
        "picture": {
            "turns": 0,
            "mirrored": false,
            "aspect_ratio": null,
            "crop": null,
            "fit": "fit",
            "upscaling": "auto",
            "deinterlace": false,
            "deblocking": "off",
            "tone_mapping": "auto",
        },
        "chapter": null,
        "chapters": [],
        "casting": null,
        "output": null,
        "visible": [],
        "skip": null,
        "stays": false, "saving_clip": null,
    })
}

#[test]
fn a_blocks_tracks_are_picked_from_what_its_window_says_off_first_for_subtitles() {
    let block = inspected(
        json!({
            "video": [],
            "subtitles": [track(1, "English"), track(2, "")],
            "audio": [track(1, "Stereo")],
        }),
        json!({"video": null, "subtitles": 2, "audio": 1}),
    );
    let mut told = Told::default().query("block.inspect", Some("w1"), block);
    let question = first("block.subtitles.select_track", Value::Null, &mut told).unwrap();
    assert_eq!(question.prompt, "Subtitles");
    let subtitles = chosen(question);
    assert_eq!(labels(&subtitles), ["Off", "English", "Track 2"]);
    assert_eq!(current(&subtitles), ["Track 2"]);
    assert_eq!(subtitles[0].args, Map::new());
    assert_eq!(subtitles[1].args["number"], json!(1));
    let audio = chosen(first("block.audio.select_track", Value::Null, &mut told).unwrap());
    assert_eq!(labels(&audio), ["Stereo"], "no off for audio");
    assert_eq!(current(&audio), ["Stereo"]);
    assert!(
        told.asked
            .iter()
            .all(|(command, target)| command != "block.inspect" || *target == window("w1")),
        "asked of the window"
    );
}

#[test]
fn an_equalizer_preset_is_picked_by_its_name() {
    let preset =
        |name: &str, own: bool| json!({"name": name, "bands": media::Bands::FLAT, "own": own});
    let listed = json!([
        preset("Flat", false),
        preset("Rock", false),
        preset("Kitchen", true)
    ]);
    let mut told = Told::default()
        .query("app.equalizer.ls", None, listed)
        .state("block.audio.equalizer.set_preset", json!("Kitchen"))
        .setting("equalizer", json!("Rock"));
    let mut ask = |command: &str, args: Value| chosen(first(command, args, &mut told).unwrap());

    for command in [
        "block.audio.equalizer.set_preset",
        "window.audio.equalizer.set_preset",
    ] {
        let presets = ask(command, Value::Null);
        assert_eq!(labels(&presets), ["Flat", "Rock", "Kitchen"]);
        assert_eq!(current(&presets), ["Kitchen"]);
        assert_eq!(presets[1].args["preset"], json!("Rock"));
    }
    let own = ask("app.equalizer.delete_preset", Value::Null);
    assert_eq!(labels(&own), ["Kitchen"], "only the user's");

    let values = ask("app.settings.set", json!({"key": "equalizer"}));
    assert_eq!(labels(&values), ["None", "Flat", "Rock", "Kitchen"]);
    assert_eq!(current(&values), ["Rock"]);
    assert_eq!(values[0].args["value"], Value::Null);
}

#[test]
fn a_settings_value_is_picked_as_settings_offers_it_or_typed_as_it_takes_it() {
    let mut told = Told::default()
        .setting("file_details", json!(false))
        .setting("subtitles.font", json!("Futura"));
    told.fonts = vec!["Avenir".to_owned(), "Futura".to_owned()];

    let details = chosen(
        first(
            "app.settings.set",
            json!({"key": "file_details"}),
            &mut told,
        )
        .unwrap(),
    );
    assert_eq!(labels(&details), ["On", "Off"]);
    assert_eq!(current(&details), ["Off"]);
    assert_eq!(details[0].args["value"], json!(true));

    let fonts = chosen(
        first(
            "app.settings.set",
            json!({"key": "subtitles.font"}),
            &mut told,
        )
        .unwrap(),
    );
    assert_eq!(labels(&fonts), ["System", "Avenir", "Futura"]);
    assert_eq!(current(&fonts), ["Futura"]);
    assert_eq!(fonts[0].args["value"], json!(""));

    let quality = first(
        "app.settings.set",
        json!({"key": "screenshots.jpeg_quality"}),
        &mut told,
    )
    .unwrap();
    assert_eq!(quality.prompt, "A number from 50 to 100");
    let Ask::Type(read) = quality.ask else {
        panic!("a number is typed");
    };
    assert_eq!(read(" 80 "), Ok(json!(80.0)));
    assert_eq!(read("101"), Err("Type a number from 50 to 100".to_owned()));

    let name = first(
        "app.settings.set",
        json!({"key": "casting.receive_name"}),
        &mut told,
    )
    .unwrap();
    assert_eq!(name.prompt, "A name; none for this computer's");
    let Ask::Type(read) = name.ask else {
        panic!("a name is typed");
    };
    assert_eq!(read(" Den "), Ok(json!("Den")));
    assert_eq!(read(""), Ok(json!("")), "none: this computer's");

    let pattern = first(
        "app.settings.set",
        json!({"key": "playlist_rows.pattern"}),
        &mut told,
    )
    .unwrap();
    assert!(pattern.prompt.starts_with("Text with {title}, {artist}"));
    let Ask::Type(read) = pattern.ask else {
        panic!("a pattern is typed");
    };
    assert_eq!(
        read(" {artist} – {title} "),
        Ok(json!("{artist} – {title}"))
    );
    assert_eq!(read(""), Ok(json!("")), "none: the file's name");

    let keys = chosen(first("app.settings.reset", Value::Null, &mut told).unwrap());
    let set = chosen(first("app.settings.set", Value::Null, &mut told).unwrap());
    assert!(
        keys.len() > set.len(),
        "the shortcuts can be put back, not typed"
    );
    let lists = |choices: &[Choice]| {
        let mut named = choices.iter().map(|choice| &choice.args["key"]);
        named.any(|key| key == "equalizer_presets")
    };
    assert!(lists(&keys) && !lists(&set), "nor the equalizer's presets");
}

#[test]
fn every_argument_given_or_asked_is_all_it_takes() {
    let seek = api::find("block.playback.seek").unwrap();
    assert!(!all_asked(seek, &Map::new(), &[]));
    assert!(all_asked(seek, &Map::new(), &["time"]));
    let time = json!({"time": 5}).as_object().unwrap().clone();
    assert!(all_asked(seek, &time, &[]));
    assert!(all_asked(api::find("app.quit").unwrap(), &Map::new(), &[]));
}

/// Play File Instead picks from the files in the block's folder, by their
/// names, the one playing picked, each given whole: one whose name isn't
/// UTF-8 by its file:// URL, any other by itself.
#[test]
fn a_file_in_its_playlist_is_picked_by_name_and_a_place_by_number() {
    let playlist = json!({
        "items": [
            {"number": 1, "title": "one.mkv", "file": "/m/one.mkv", "url": null},
            {"number": 2, "title": "", "file": null, "url": "https://example.com/two"},
            {"number": 3, "title": "three.mkv", "file": "/m/three.mkv", "url": null}
        ],
        "playing": 3,
        "next": null
    });
    let mut told = Told::default().query("block.playlist.ls", Some("w1"), playlist);
    for (command, arg, place) in [
        ("block.playlist.play", "number", json!(2)),
        ("block.playlist.remove", "numbers", json!([2])),
        ("block.playlist.reveal", "numbers", json!([2])),
    ] {
        let question = first(command, Value::Null, &mut told).unwrap();
        assert_eq!(question.prompt, "File");
        let files = chosen(question);
        assert_eq!(labels(&files), ["one.mkv", "File 2", "three.mkv"]);
        assert_eq!(current(&files), ["three.mkv"]);
        assert_eq!(files[1].args[arg], place, "{command}");
    }
    let question = first("block.playlist.move", Value::Null, &mut told).unwrap();
    assert_eq!(question.prompt, "Move");
    assert_eq!(chosen(question)[0].args["from"], json!([1]));
    let to = first("block.playlist.move", json!({"from": [1]}), &mut told).unwrap();
    let places = chosen(to);
    assert_eq!(labels(&places), ["1", "2", "3"]);
    assert_eq!(places[2].detail.as_deref(), Some("three.mkv"));
    assert_eq!(places[2].args["to"], json!(3));

    // None to pick from, with no block to ask.
    let mut none = Told::default();
    let files = chosen(first("block.playlist.play", Value::Null, &mut none).unwrap());
    assert!(files.is_empty());
}

#[test]
fn a_file_to_play_instead_is_picked_from_the_folder_and_given_whole() {
    let odd = PathBuf::from(OsStr::from_bytes(b"/m\xff/a\xfe.mkv"));
    let plain = PathBuf::from("/m/b.mkv");
    let mut told = Told::default();
    told.folder = (vec![odd.clone(), plain], Some(odd));
    let question = first("block.playback.play_file", Value::Null, &mut told).unwrap();
    assert_eq!(question.prompt, "File");
    let files = chosen(question);
    assert_eq!(labels(&files), ["a\u{fffd}.mkv", "b.mkv"]);
    assert_eq!(current(&files), ["a\u{fffd}.mkv"]);
    assert_eq!(files[0].args["path"], json!("file:///m%FF/a%FE.mkv"));
    assert_eq!(files[1].args["path"], json!("/m/b.mkv"));
}

#[test]
fn a_block_is_picked_by_its_number_as_read_and_a_part_of_its_file_by_tenths() {
    let blocks = json!([
        listed("b1", None, "One", 1, 1, false),
        listed("b2", Some("Mine"), "Two", 2, 3, true),
        listed("b3", None, "Three", 3, 2, false),
    ]);
    let mut told = Told::default().query("block.ls", Some("w1"), blocks);
    let question = first("block.focus.number", Value::Null, &mut told).unwrap();
    assert_eq!(question.prompt, "Block");
    let read = chosen(question);
    assert_eq!(labels(&read), ["1", "2", "3"]);
    let names: Vec<_> = read.iter().map(|choice| choice.detail.as_deref()).collect();
    assert_eq!(names, [Some("One"), Some("Three"), Some("Mine")]);
    assert_eq!(current(&read), ["3"], "the one keys go to");
    assert_eq!(read[1].args["number"], json!(2));

    for command in [
        "block.playback.seek_to_percent",
        "window.playback.seek_to_percent",
        "app.playback.seek_to_percent",
    ] {
        let tenths = chosen(first(command, Value::Null, &mut told).unwrap());
        assert_eq!(
            labels(&tenths),
            [
                "0%", "10%", "20%", "30%", "40%", "50%", "60%", "70%", "80%", "90%", "100%"
            ],
            "{command}"
        );
        assert_eq!(tenths[5].args["percent"], json!(50));
    }
}

#[test]
fn a_floating_block_is_sized_and_placed_from_lists() {
    let ask = |command: &'static str, state: Value| {
        let mut told = Told::default().state(command, state);
        chosen(first(command, Value::Null, &mut told).unwrap())
    };
    let size = |state| ask("block.float.set_size", state);
    let widths = size(json!({"width": 33.2, "height": null}));
    assert_eq!(labels(&widths), ["20%", "25%", "33%", "50%", "75%"]);
    assert_eq!(current(&widths), ["33%"]);
    assert_eq!(json!(widths[1].args), json!({"width": 25}));
    let tall = size(json!({"width": 33, "height": 20}));
    assert_eq!(current(&tall), [""; 0], "not as high as its picture");

    let place = |state| ask("block.float.set_position", state);
    let places = place(json!({"x": 100, "y": 50}));
    assert_eq!(
        labels(&places),
        [
            "Top Left",
            "Top",
            "Top Right",
            "Left",
            "Middle",
            "Right",
            "Bottom Left",
            "Bottom",
            "Bottom Right",
        ]
    );
    assert_eq!(current(&places), ["Right"]);
    assert_eq!(json!(places[2].args), json!({"x": 100, "y": 0}));
    assert_eq!(current(&place(json!({"x": 40, "y": 50}))), [""; 0]);
    for nowhere in [size(Value::Null), place(Value::Null)] {
        assert_eq!(current(&nowhere), [""; 0], "it doesn't float");
    }
}

#[test]
fn blocks_that_float_have_no_place_among_those_offered() {
    let ask = |command: &str, front: u64| {
        let floats = |mut block: Value| {
            block["floating"] = json!({"x": 100, "y": 100, "width": 33, "height": null});
            block
        };
        let blocks = json!([
            listed("b1", None, "One", 1, 1, front == 1),
            listed("b2", None, "Two", 2, 2, front == 2),
            floats(listed("b3", None, "Three", 3, 3, front == 3)),
            floats(listed("b4", None, "Four", 4, 4, front == 4)),
        ]);
        let mut told = Told::default().query("block.ls", Some("w1"), blocks);
        chosen(first(command, Value::Null, &mut told).unwrap())
    };
    let places = ask("block.move", 1);
    assert_eq!(labels(&places), ["1", "2"]);
    assert_eq!(current(&places), ["1"]);
    let joining = ask("block.move", 3);
    assert_eq!(labels(&joining), ["1", "2", "3"], "one more with it");
    assert_eq!(joining[2].detail, None, "no block is there");
    assert_eq!(joining[2].args["position"], json!(3));
    assert_eq!(current(&joining), [""; 0]);

    assert_eq!(labels(&ask("block.place", 1)), ["2"]);
    assert_eq!(labels(&ask("block.place", 3)), ["1", "2"]);
    assert_eq!(labels(&ask("block.swap", 1)), ["2", "3", "4"]);
}

/// `command`, on any system, and that it takes `arg`.
#[track_caller]
fn takes(command: &str, arg: &str) -> &'static Spec {
    let spec = api::defined(command).unwrap_or_else(|| panic!("no command {command}"));
    let args: Vec<_> = spec.args.iter().map(|arg| arg.name).collect();
    assert!(args.contains(&arg), "{command} takes {args:?}, not {arg}");
    spec
}

#[test]
fn each_argument_the_palette_lists_choices_for_is_a_commands() {
    for (command, arg, ..) in LISTED {
        takes(command, arg);
    }
    let (command, arg, _) = SETTING_VALUE;
    takes(command, arg);
    assert!(api::defined(OPENED).is_some());
    for (command, _) in NONE_CALLED {
        let spec = api::defined(command).unwrap();
        let none = spec
            .args
            .iter()
            .any(|arg| matches!(arg.kind, Kind::Choice(_)) && !arg.required);
        assert!(none, "{command} has no optional choice of words");
    }
}

#[test]
#[should_panic(expected = "block.playback.set_speed takes [\"speed\"], not rate")]
fn an_argument_no_command_takes_is_found() {
    takes("block.playback.set_speed", "rate");
}
