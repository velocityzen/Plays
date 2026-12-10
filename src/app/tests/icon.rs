use std::cell::RefCell;
use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{App, TestAppContext};
use serde_json::{Value, json};

use super::theme::{self, svg};
use super::*;
use crate::api::{self, Error, Invocation};
use crate::files;
use crate::settings::fields::ICON_COLORS;
use crate::settings::{Rgb, Save};

/// Each color shown, and when.
type Shown = Rc<RefCell<Vec<(IconColor, Moment)>>>;

/// The app set up as for a test, `settings` changed as Plays starts, its
/// icon followed by a stand-in, whose colors shown are returned.
fn following(cx: &mut TestAppContext, settings: impl FnOnce(&mut Settings)) -> Shown {
    cx.update(crate::app::set_up_for_tests);
    cx.update(|cx| Settings::update(cx, Save::Later, settings));
    let shown = Shown::default();
    let shows = Rc::clone(&shown);
    cx.update(|cx| {
        follow_with(
            move |color, moment| shows.borrow_mut().push((color, moment)),
            cx,
        )
    });
    shown
}

fn run(cx: &mut TestAppContext, command: &str, args: Value) -> Result<Value, Error> {
    let done = cx.update(|cx| api::run(Invocation::new(command).with_args(args), cx));
    cx.run_until_parked();
    done
}

fn set_icon(cx: &mut TestAppContext, color: &str) -> Result<Value, Error> {
    run(
        cx,
        "app.settings.set",
        json!({"key": "icon_color", "value": color}),
    )
}

/// What was shown since last asked.
fn taken(shown: &Shown) -> Vec<(IconColor, Moment)> {
    shown.borrow_mut().drain(..).collect()
}

#[gpui::test]
fn shows_the_color_settings_have_as_plays_starts_and_each_one_picked(cx: &mut TestAppContext) {
    let shown = following(cx, |_| {});
    assert_eq!(taken(&shown), [(IconColor::Pink, Moment::Launch)]);

    set_icon(cx, "blue").unwrap();
    assert_eq!(taken(&shown), [(IconColor::Blue, Moment::Picked)]);
    run(
        cx,
        "app.settings.set",
        json!({"key": "theme", "value": "dark"}),
    )
    .unwrap();
    assert_eq!(taken(&shown), [], "another setting");
    set_icon(cx, "white").unwrap();
    assert_eq!(taken(&shown), [(IconColor::White, Moment::Picked)]);
    run(cx, "app.settings.reset", json!({"key": "icon_color"})).unwrap();
    assert_eq!(
        cx.update(|cx: &mut App| cx.global::<Settings>().icon_color),
        IconColor::Pink
    );
    assert_eq!(taken(&shown), [(IconColor::Pink, Moment::Picked)]);
}

#[gpui::test]
fn shows_the_color_kept_as_plays_starts_with_it(cx: &mut TestAppContext) {
    let shown = following(cx, |settings| settings.icon_color = IconColor::Black);
    assert_eq!(taken(&shown), [(IconColor::Black, Moment::Launch)]);
}

#[gpui::test]
fn shows_nothing_again_for_the_same_color_another_setting_or_one_refused(cx: &mut TestAppContext) {
    let shown = following(cx, |settings| settings.icon_color = IconColor::Green);
    taken(&shown);

    set_icon(cx, "green").unwrap();
    run(
        cx,
        "app.settings.set",
        json!({"key": "theme", "value": "dark"}),
    )
    .unwrap();
    assert_eq!(taken(&shown), [], "the same color, or the theme");

    for refused in [json!("teal"), json!("Green"), json!(3), Value::Null] {
        let refused = run(
            cx,
            "app.settings.set",
            json!({"key": "icon_color", "value": refused}),
        );
        assert!(refused.is_err(), "{refused:?}");
    }
    assert_eq!(
        cx.update(|cx: &mut App| cx.global::<Settings>().icon_color),
        IconColor::Green
    );
    assert_eq!(taken(&shown), [], "a color Plays has none of");
}

/// Every color, as Settings offer them.
fn every() -> Vec<IconColor> {
    ICON_COLORS.iter().map(|&(color, _)| color).collect()
}

/// What Settings call each color, as `every` has them.
fn names() -> Vec<&'static str> {
    ICON_COLORS.iter().map(|&(_, name)| name).collect()
}

#[test]
fn the_settings_offer_each_color_once_by_its_name() {
    assert_eq!(IconColor::default(), IconColor::Pink);
    assert_eq!(
        names(),
        [
            "Pink", "Red", "Orange", "Yellow", "Green", "Blue", "Purple", "Grey", "Black", "White"
        ]
    );
    let colors = every();
    for color in &colors {
        let offered = colors.iter().filter(|each| *each == color).count();
        assert_eq!(offered, 1, "{color:?}");
    }
}

/// The lines of resources/macos/icon-colors.tsv, which script/bundle-macos
/// compiles: each name, fill and glyph.
fn compiled() -> Vec<(String, String, String)> {
    let table = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/resources/macos/icon-colors.tsv"
    ));
    table
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| {
            let parts: Vec<&str> = line.split('\t').collect();
            assert_eq!(parts.len(), 3, "{line:?}");
            (parts[0].into(), parts[1].into(), parts[2].into())
        })
        .collect()
}

#[test]
fn the_app_bundle_is_given_each_color_but_pink_with_its_glyph() {
    let colors = compiled();
    let named: Vec<&str> = colors.iter().map(|(name, ..)| name.as_str()).collect();
    assert_eq!(named, names()[1..], "Pink is the bundle's own");
    for ((name, fill, glyph), color) in colors.iter().zip(&every()[1..]) {
        assert_eq!(*glyph, format!("#{:06x}", color.glyph().0), "{name}");
        let parts: Vec<f64> = fill
            .strip_prefix("display-p3:")
            .unwrap_or_else(|| panic!("{name}'s {fill} is display P3"))
            .split(',')
            .map(|part| part.parse().unwrap())
            .collect();
        assert_eq!(parts.len(), 4, "{name}'s {fill}");
        assert!(
            parts.iter().all(|part| (0.0..=1.0).contains(part)),
            "{name}'s {fill}"
        );
    }
    let fills: Vec<&str> = colors.iter().map(|(_, fill, _)| fill.as_str()).collect();
    let mut different = fills.clone();
    different.sort();
    different.dedup();
    assert_eq!(different.len(), fills.len(), "each its own: {fills:?}");
}

/// Plays' icon as installed on Linux.
fn installed() -> String {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/resources/linux/icons/hicolor/scalable/apps/plays.svg"
    );
    fs::read_to_string(path).unwrap()
}

#[test]
fn the_icon_theme_has_plays_icon_drawn_in_each_color() {
    assert_eq!(
        svg(IconColor::Pink),
        installed(),
        "Pink is the one installed"
    );
    let stop = |color: Rgb| format!(r##"stop-color="#{:06x}""##, color.0);
    let (pink_top, pink_bottom) = IconColor::Pink.gradient();
    for color in &every()[1..] {
        let drawn = svg(*color);
        let (top, bottom) = color.gradient();
        assert!(drawn.contains(&stop(top)), "{color:?}: {drawn}");
        assert!(drawn.contains(&stop(bottom)), "{color:?}: {drawn}");
        assert!(!drawn.contains(&stop(pink_top)), "{color:?}");
        assert!(!drawn.contains(&stop(pink_bottom)), "{color:?}");
        let white_glyph = drawn.contains(r##"stroke="#fff""##);
        assert_eq!(white_glyph, *color != IconColor::White, "{color:?}");
    }
    assert!(svg(IconColor::White).contains(r##"stroke="#1c1c1e""##));
    let mut drawn: Vec<String> = every().into_iter().map(svg).collect();
    drawn.sort();
    drawn.dedup();
    assert_eq!(drawn.len(), ICON_COLORS.len(), "each different");
}

#[test]
fn the_icon_is_in_the_users_data_folder_or_their_homes() {
    let os = |path: &str| Some(OsString::from(path));
    let icon = "icons/hicolor/scalable/apps/plays.svg";
    assert_eq!(
        theme::path(os("/data"), os("/home/ann")),
        Some(PathBuf::from("/data").join(icon))
    );
    for data in [None, os(""), os("data")] {
        assert_eq!(
            theme::path(data.clone(), os("/home/ann")),
            Some(PathBuf::from("/home/ann/.local/share").join(icon)),
            "{data:?}, which isn't a full path"
        );
    }
    assert_eq!(theme::path(None, None), None, "no home");
    assert_eq!(theme::path(os("data"), os("")), None, "nor one");
}

#[test]
fn the_icon_is_written_in_the_theme_only_where_it_isnt_so() {
    let folder = files::test_folder("icon-theme");
    let path = folder.join("icons/hicolor/scalable/apps/plays.svg");
    let read = || fs::read_to_string(&path).ok();

    assert!(!theme::keep(&path, IconColor::Pink).unwrap(), "none there");
    assert_eq!(read(), None, "launchers show the one installed");

    assert!(theme::keep(&path, IconColor::Blue).unwrap());
    assert_eq!(read(), Some(svg(IconColor::Blue)), "its folders made");
    let written = fs::metadata(&path).unwrap().modified().unwrap();
    assert!(!theme::keep(&path, IconColor::Blue).unwrap(), "so already");
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), written);

    assert!(theme::keep(&path, IconColor::Pink).unwrap());
    assert_eq!(read(), Some(installed()), "back as installed");
    assert!(!theme::keep(&path, IconColor::Pink).unwrap());

    fs::write(&path, "an older icon").unwrap();
    assert!(theme::keep(&path, IconColor::Pink).unwrap(), "over another");
    assert_eq!(read(), Some(installed()));
}

#[test]
fn an_icon_that_cant_be_written_is_said_so() {
    let folder = files::test_folder("icon-theme-blocked");
    fs::create_dir_all(&folder).unwrap();
    // A file where its folders would be.
    fs::write(folder.join("icons"), "not a folder").unwrap();
    let path = folder.join("icons/hicolor/scalable/apps/plays.svg");
    assert!(theme::keep(&path, IconColor::Red).is_err());
    assert!(theme::keep(&path, IconColor::Pink).is_err(), "nor read");

    // A folder where the icon would be.
    let taken = folder.join("taken/plays.svg");
    fs::create_dir_all(&taken).unwrap();
    assert!(theme::keep(&taken, IconColor::Red).is_err());
    assert!(taken.is_dir(), "left as it was");
}
