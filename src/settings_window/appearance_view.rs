//! Appearance: the theme, the icon's color, how panels look, and which of
//! them show over the video, with what's in them.

use gpui::{Context, Window};

use super::form::{Group, Row, group, row_for, set, swatches_of};
use super::{Pane, SettingsView};
use crate::settings::fields::{Field, setting};
use crate::settings::{Settings, fields};
use ui::components::{Segmented, Switch};
use ui::theme::Theme;
use ui::theme::settings::APPEARANCE_COLOR;

pub(super) struct AppearancePane;

impl Pane for AppearancePane {
    fn name(&self) -> &'static str {
        "Appearance"
    }

    fn icon(&self) -> &'static str {
        "appearance"
    }

    fn color(&self) -> u32 {
        APPEARANCE_COLOR
    }

    fn content(
        &self,
        _: &mut SettingsView,
        s: &Settings,
        _: &Theme,
        _: &mut Window,
        _: &mut Context<SettingsView>,
    ) -> Vec<Group> {
        vec![
            group(
                None,
                vec![
                    row_for(
                        &setting::THEME,
                        None,
                        Segmented::new("theme", &fields::THEMES, s.theme)
                            .on_select(|&v, _, cx| set(&setting::THEME, v, cx)),
                    ),
                    row_for(
                        &setting::ICON_COLOR,
                        None,
                        swatches_of(
                            "icon-color",
                            &setting::ICON_COLOR,
                            &fields::ICON_COLORS,
                            s.icon_color,
                            |color| color.gradient().1,
                        ),
                    )
                    .found_by(["Dock"]),
                    row_for(
                        &setting::PANELS,
                        None,
                        Segmented::new("panels", &fields::PANELS, s.panels)
                            .on_select(|&v, _, cx| set(&setting::PANELS, v, cx)),
                    )
                    .found_by(["menus", "sheets"]),
                ],
            ),
            group(Some("Over the video"), over_video_rows(s)),
        ]
    }
}

/// Each panel over the video on or off, with how the controls and the top
/// bar show under theirs.
fn over_video_rows(s: &Settings) -> Vec<Row> {
    let shown = s.over_video;
    vec![
        panel_row(&setting::OVER_VIDEO_CONTROLS, None, shown.controls)
            .found_by(["seek bar", "buttons"]),
        row_for(
            &setting::CONTROLS,
            None,
            Segmented::new("controls", &fields::CONTROLS, s.controls)
                .on_select(|&v, _, cx| set(&setting::CONTROLS, v, cx)),
        ),
        row_for(
            &setting::CONTROLS_SIZE,
            None,
            Segmented::new("controls-size", &fields::CONTROLS_SIZES, s.controls_size)
                .on_select(|&v, _, cx| set(&setting::CONTROLS_SIZE, v, cx)),
        ),
        panel_row(&setting::OVER_VIDEO_TOP_BAR, None, shown.top_bar),
        row_for(
            &setting::FILE_NAMES,
            None,
            Segmented::new("file-names", &fields::FILE_NAMES, s.file_names)
                .on_select(|&v, _, cx| set(&setting::FILE_NAMES, v, cx)),
        )
        .found_by(["extension"]),
        row_for(
            &setting::FILE_DETAILS,
            Some("Picture size, frame rate and codecs, beside the name".into()),
            Switch::new("file-details", s.file_details)
                .on_toggle(|&on, _, cx| set(&setting::FILE_DETAILS, on, cx)),
        ),
        panel_row(
            &setting::OVER_VIDEO_TRACK_SWITCHER,
            Some("What a shortcut picks, such as a track, speed or crop"),
            shown.track_switcher,
        )
        .found_by(["aspect ratio", "tone mapping"]),
        panel_row(
            &setting::OVER_VIDEO_NOTES,
            Some("What a shortcut changes, such as the volume (errors always show)"),
            shown.notes,
        ),
    ]
}

/// A panel over the video on or off, its switch's id its setting's key.
fn panel_row(field: &'static Field, hint: Option<&'static str>, on: bool) -> Row {
    row_for(
        field,
        hint.map(Into::into),
        Switch::new(field.key.as_ref(), on).on_toggle(move |&on, _, cx| set(field, on, cx)),
    )
}

#[cfg(test)]
#[path = "tests/appearance_view.rs"]
mod tests;
