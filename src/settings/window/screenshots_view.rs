//! Screenshots: where they go, in what format, and what goes in them.

use gpui::prelude::*;
use gpui::{AnyElement, App, Context, PathPromptOptions, SharedString, Window, div};

use super::form::{Group, group, labeled_slider, row_for, set, slide};
use super::{Pane, SettingsView};
use crate::files;
use crate::settings::fields::setting;
use crate::settings::{
    JPEG_QUALITY_RANGE, ScreenshotFormat, ScreenshotHdr, ScreenshotSettings, Settings, fields,
};
use ui::components::{Button, Segmented, Slider, Switch};
use ui::theme::Theme;
use ui::theme::settings::SCREENSHOTS_COLOR;

pub(super) struct ScreenshotsPane;

impl Pane for ScreenshotsPane {
    fn name(&self) -> &'static str {
        "Screenshots"
    }

    fn icon(&self) -> &'static str {
        "screenshot"
    }

    fn color(&self) -> u32 {
        SCREENSHOTS_COLOR
    }

    fn content(
        &self,
        view: &mut SettingsView,
        s: &Settings,
        _: &Theme,
        _: &mut Window,
        _: &mut Context<SettingsView>,
    ) -> Vec<Group> {
        let shots = &s.screenshots;
        let jpeg = shots.format == ScreenshotFormat::Jpeg;
        let mut saving = vec![
            row_for(
                &setting::SCREENSHOTS_FOLDER,
                Some(folder_text(shots)),
                folder_buttons(shots),
            ),
            row_for(
                &setting::SCREENSHOTS_FORMAT,
                None,
                Segmented::new("screenshot-format", &fields::FORMATS, shots.format)
                    .on_select(|&v, _, cx| set(&setting::SCREENSHOTS_FORMAT, v, cx)),
            ),
        ];
        if jpeg {
            saving.push(row_for(
                &setting::SCREENSHOTS_JPEG_QUALITY,
                Some("Higher keeps more detail in bigger files.".into()),
                quality_slider(view, shots.jpeg_quality()),
            ));
        }
        vec![
            group(Some("Saving"), saving),
            group(
                Some("Picture"),
                vec![
                    row_for(
                        &setting::SCREENSHOTS_SUBTITLES,
                        Some("Draw in the subtitles showing.".into()),
                        Switch::new("screenshot-subtitles", shots.subtitles)
                            .on_toggle(|&on, _, cx| set(&setting::SCREENSHOTS_SUBTITLES, on, cx)),
                    ),
                    row_for(
                        &setting::SCREENSHOTS_HDR,
                        Some(
                            if jpeg {
                                "JPEGs are always SDR: HDR10, HLG and Dolby Vision are saved as \
                                 an SDR screen shows them."
                            } else {
                                "SDR saves HDR10, HLG and Dolby Vision as an SDR screen shows \
                                 them. HDR keeps them as they are, in a 16-bit PNG that only \
                                 HDR-aware apps show right."
                            }
                            .into(),
                        ),
                        Segmented::new(
                            "screenshot-hdr",
                            &fields::HDRS,
                            if jpeg { ScreenshotHdr::Sdr } else { shots.hdr },
                        )
                        .disabled(jpeg)
                        .on_select(|&v, _, cx| set(&setting::SCREENSHOTS_HDR, v, cx)),
                    ),
                ],
            ),
        ]
    }
}

/// The folder screenshots go to, home shortened to `~`.
fn folder_text(shots: &ScreenshotSettings) -> SharedString {
    let Some(folder) = shots.folder() else {
        return "This system has no folder for them".into();
    };
    files::shown(&folder).into()
}

fn folder_buttons(shots: &ScreenshotSettings) -> impl IntoElement {
    let folder = shots.folder();
    let chosen = shots.folder.is_some();
    div()
        .flex()
        .flex_none()
        .gap_2()
        .when_some(folder, |this, folder| {
            this.child(
                Button::new("screenshot-folder-show", "Show").on_click(move |_, _, cx| {
                    if let Err(err) = std::fs::create_dir_all(&folder) {
                        log::warn!("can't make {}: {err}", folder.display());
                    }
                    cx.open_with_system(&folder);
                }),
            )
        })
        .when(chosen, |this| {
            this.child(
                Button::new("screenshot-folder-default", "Use Pictures").on_click(|_, _, cx| {
                    set(&setting::SCREENSHOTS_FOLDER, serde_json::Value::Null, cx)
                }),
            )
        })
        .child(
            Button::new("screenshot-folder-choose", "Choose…")
                .on_click(|_, _, cx| choose_folder(cx)),
        )
}

/// Ask for a folder with the system's dialog, and save screenshots there.
fn choose_folder(cx: &mut App) {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("Choose".into()),
    });
    cx.spawn(async move |cx| {
        if let Ok(Ok(Some(paths))) = picked.await
            && let Some(folder) = paths.into_iter().next()
        {
            let folder = media::source::address(&folder);
            cx.update(|cx| set(&setting::SCREENSHOTS_FOLDER, folder, cx))
                .ok();
        }
    })
    .detach();
}

/// JPEG quality, in steps of 1.
fn quality_slider(view: &mut SettingsView, value: u8) -> AnyElement {
    let id = "jpeg-quality";
    let (low, high) = (
        f32::from(*JPEG_QUALITY_RANGE.start()),
        f32::from(*JPEG_QUALITY_RANGE.end()),
    );
    let position = (f32::from(value) - low) / (high - low);
    labeled_slider(
        Slider::new(id, position, view.drag(id)).on_change(move |event, _, cx| {
            let quality = (low + event.value * (high - low)).round() as u8;
            slide(&setting::SCREENSHOTS_JPEG_QUALITY, quality, event.slide, cx);
        }),
        value.to_string(),
    )
}

#[cfg(test)]
#[path = "tests/screenshots_view.rs"]
mod tests;
