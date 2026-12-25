//! Music Mode: how an audio file's block looks, what plays behind its
//! cover, whether its quality shows and whether a blur of the cover fills
//! the block.

use gpui::{Context, Window};

use super::form::{Group, group, row_for, select, set};
use super::{Pane, SettingsView};
use crate::settings::fields::setting;
use crate::settings::{Settings, fields};
use ui::components::Switch;
use ui::theme::Theme;
use ui::theme::settings::MUSIC_MODE_COLOR;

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
        view: &mut SettingsView,
        s: &Settings,
        _: &Theme,
        _: &mut Window,
        cx: &mut Context<SettingsView>,
    ) -> Vec<Group> {
        let mode = s.music_mode;
        vec![group(
            None,
            vec![
                row_for(
                    &setting::MUSIC_MODE_VISUALIZER,
                    Some("The speaker moves with the level, the wave with the pitches".into()),
                    select(
                        view,
                        "visualizer",
                        &setting::MUSIC_MODE_VISUALIZER,
                        &fields::VISUALIZERS,
                        mode.visualizer,
                        cx,
                    ),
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
                row_for(
                    &setting::MUSIC_MODE_COVER_BACKGROUND,
                    Some("A blur of the cover's colors fills the block under the cover".into()),
                    Switch::new("cover-background", mode.cover_background)
                        .on_toggle(|&on, _, cx| set(&setting::MUSIC_MODE_COVER_BACKGROUND, on, cx)),
                ),
            ],
        )]
    }
}
