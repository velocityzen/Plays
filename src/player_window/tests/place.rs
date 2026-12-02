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

#[test]
fn finds_the_screen_by_its_id_or_else_its_name() {
    let connected = [screen(1, "Built-in"), screen(5, "Studio")];
    assert_eq!(place(5, Some("Other")).find(&connected), Some(5), "by id");
    assert_eq!(
        place(9, Some("Studio")).find(&connected),
        Some(5),
        "by name"
    );
    assert_eq!(place(9, Some("Gone")).find(&connected), None);
    assert_eq!(place(9, None).find(&connected), None);

    let twins = [screen(2, "Studio"), screen(3, "Studio")];
    assert_eq!(
        place(9, Some("Studio")).find(&twins),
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

/// Plays 0.3 saved a place's screen as its display.
#[test]
fn a_place_saved_with_its_display_loads() {
    let text = r#"{"display": 5, "name": "Studio", "x": 10, "y": 20, "width": 800, "height": 600}"#;
    let loaded = serde_json::from_str::<Place>(text).unwrap();
    assert_eq!(loaded.screen, 5);
    assert_eq!(loaded.name.as_deref(), Some("Studio"));
}
