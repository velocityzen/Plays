//! Music Mode: how an audio file's block looks, what plays behind its
//! cover and whether its quality shows.

use gpui::{AnyElement, Context, Window};

use super::form::{group, row_for, set};
use super::{Pane, SettingsView};
use crate::settings::fields::setting;
use crate::settings::{Settings, fields};
use crate::ui::components::{Segmented, Switch};
use crate::ui::theme::Theme;
use crate::ui::theme::settings::MUSIC_MODE_COLOR;

pub(super) struct MusicPane;

impl Pane for MusicPane {
    fn name(&self) -> &'static str {
        "Music"
    }

    fn icon(&self) -> &'static str {
        "music"
    }

    fn color(&self) -> u32 {
        MUSIC_MODE_COLOR
    }

    fn content(
        &self,
        _: &mut SettingsView,
        s: &Settings,
        _: &Theme,
        _: &mut Window,
        _: &mut Context<SettingsView>,
    ) -> Vec<AnyElement> {
        let mode = s.music_mode;
        vec![group(
            None,
            vec![
                row_for(
                    &setting::MUSIC_MODE_VISUALIZER,
                    Some("What plays behind an audio file's cover".into()),
                    Segmented::new("visualizer", &fields::VISUALIZERS, mode.visualizer)
                        .on_select(|&v, _, cx| set(&setting::MUSIC_MODE_VISUALIZER, v, cx)),
                ),
                row_for(
                    &setting::MUSIC_MODE_SHOW_QUALITY,
                    Some(
                        "Its codec, bits, sample rate, channels and bit rate, under its tags"
                            .into(),
                    ),
                    Switch::new("show-quality", mode.show_quality)
                        .on_toggle(|&on, _, cx| set(&setting::MUSIC_MODE_SHOW_QUALITY, on, cx)),
                ),
            ],
        )]
    }
}
