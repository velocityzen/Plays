use super::*;

fn screen(id: u32, name: &str) -> Screen {
    Screen {
        id,
        name: name.to_owned(),
        bounds: Bounds::default(),
        built_in: false,
    }
}

fn place(screen: u32, name: Option<&str>) -> Place {
    Place {
        screen,
        name: name.map(str::to_owned),
        x: 10.,
        y: 20.,
        width: 800.,
        height: 600.,
    }
}

#[gpui::test]
fn a_closed_windows_place_is_saved_off_the_ui_thread(cx: &mut gpui::TestAppContext) {
    let folder = Folder::for_test("place-saved");
    let path = folder.file(PLAYER_FILE).unwrap();
    cx.update(|cx| {
        cx.set_global(folder);
        crate::screens::hooks::remember(vec![screen(1, "Studio")], cx);
        keep(place(1, None), cx);
        assert!(!path.exists(), "not on the UI thread");
    });
    cx.run_until_parked();
    let saved = cx.update(|cx| Place::load(PLAYER_FILE, cx));
    assert_eq!(
        saved,
        Some(place(1, Some("Studio"))),
        "with its screen's name"
    );
}

#[test]
fn finds_the_screen_by_its_id_or_else_its_name() {
    let connected = [screen(1, "Built-in"), screen(5, "Studio")];
    assert_eq!(
        place(5, Some("Other")).find_screen(&connected),
        Some(5),
        "by id"
    );
    assert_eq!(
        place(9, Some("Studio")).find_screen(&connected),
        Some(5),
        "by name"
    );
    assert_eq!(place(9, Some("Gone")).find_screen(&connected), None);
    assert_eq!(place(9, None).find_screen(&connected), None);

    let twins = [screen(2, "Studio"), screen(3, "Studio")];
    assert_eq!(
        place(9, Some("Studio")).find_screen(&twins),
        None,
        "not one of two of the same name"
    );
}

#[test]
fn a_place_saves_and_loads_as_it_was() {
    let saved = Place {
        name: Some("Studio".into()),
        ..place(5, None)
    };
    let text = serde_json::to_string(&saved).unwrap();
    assert_eq!(serde_json::from_str::<Place>(&text).unwrap(), saved);
    assert_eq!(saved.bounds().origin, point(px(10.), px(20.)));
}
