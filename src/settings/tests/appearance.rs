use super::*;

#[test]
fn each_panel_is_named_by_its_key_and_switched_alone() {
    let alone = [
        (
            Panel::Controls,
            OverVideo {
                controls: true,
                ..OverVideo::NONE
            },
        ),
        (
            Panel::TopBar,
            OverVideo {
                top_bar: true,
                ..OverVideo::NONE
            },
        ),
        (
            Panel::TrackSwitcher,
            OverVideo {
                track_switcher: true,
                ..OverVideo::NONE
            },
        ),
        (
            Panel::Notes,
            OverVideo {
                notes: true,
                ..OverVideo::NONE
            },
        ),
    ];
    assert_eq!(alone.map(|(panel, _)| panel), Panel::ALL);
    for (at, (panel, shown)) in alone.into_iter().enumerate() {
        assert_eq!(shown.visible(), [panel.key()]);
        assert!(shown.shown()[at] && panel.shows(shown));
        assert_eq!(OverVideo::NONE.switched(Some(panel), |on| !on), shown);
        assert_eq!(
            OverVideo::NONE.with(Some(panel), OverVideo::default()),
            shown
        );
    }
}

#[test]
fn panels_shown_by_name_are_those_named_whatever_the_order() {
    for bits in 0..16_u8 {
        let over_video = OverVideo {
            controls: bits & 1 != 0,
            top_bar: bits & 2 != 0,
            track_switcher: bits & 4 != 0,
            notes: bits & 8 != 0,
        };
        let mut visible = over_video.visible();
        assert_eq!(OverVideo::showing(&visible), over_video, "{visible:?}");
        visible.reverse();
        assert_eq!(OverVideo::showing(&visible), over_video, "{visible:?}");
    }
    assert_eq!(
        OverVideo::showing(&["notes", "bars"]),
        OverVideo {
            notes: true,
            ..OverVideo::NONE
        },
        "what it doesn't know passed over"
    );
}
