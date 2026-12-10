//! Video: how the picture fills its block, its gamma and tone mapping,
//! what shows where it's see-through, and decoding, deinterlacing and
//! deblocking.

use gpui::{AnyElement, Context, Window};

use super::form::{Group, group, labeled_slider, row, row_for, set, slide, swatches};
use super::{Pane, SettingsView};
use crate::settings::fields::{Field, setting};
use crate::settings::{GAMMA_RANGE, Settings, TRANSPARENCY_COLORS, Transparency, fields};
use crate::ui::components::{Segmented, Slider, Switch};
use crate::ui::theme::Theme;
use crate::ui::theme::settings::VIDEO_COLOR;

pub(super) struct VideoPane;

impl Pane for VideoPane {
    fn name(&self) -> &'static str {
        "Video"
    }

    fn icon(&self) -> &'static str {
        "screen"
    }

    fn color(&self) -> u32 {
        VIDEO_COLOR
    }

    fn content(
        &self,
        view: &mut SettingsView,
        s: &Settings,
        _: &Theme,
        _: &mut Window,
        _: &mut Context<SettingsView>,
    ) -> Vec<Group> {
        let [sdr_gamma, hdr_gamma] = s.gamma();
        vec![
            group(
                Some("Picture"),
                vec![
                    row_for(
                        &setting::VIDEO_FIT,
                        None,
                        Segmented::new("fit", &fields::FITS, s.video_fit)
                            .on_select(|&v, _, cx| set(&setting::VIDEO_FIT, v, cx)),
                    ),
                    row_for(
                        &setting::UPSCALING,
                        Some("How video drawn bigger than it is fills the pixels between its own: Sharp and Nearest keep pixel art in blocks.".into()),
                        Segmented::new("upscaling", &fields::UPSCALINGS, s.upscaling)
                            .on_select(|&v, _, cx| set(&setting::UPSCALING, v, cx)),
                    ),
                    row_for(
                        &setting::SDR_GAMMA,
                        None,
                        gamma_slider(view, "sdr-gamma", &setting::SDR_GAMMA, sdr_gamma),
                    ),
                    row_for(
                        &setting::HDR_GAMMA,
                        Some("Gamma for HDR10, HLG and Dolby Vision video.".into()),
                        gamma_slider(view, "hdr-gamma", &setting::HDR_GAMMA, hdr_gamma),
                    ),
                    row_for(
                        &setting::TONE_MAPPING,
                        None,
                        Segmented::new("tone-mapping", &fields::TONE_MAPPINGS, s.tone_mapping)
                            .on_select(|&v, _, cx| set(&setting::TONE_MAPPING, v, cx)),
                    ),
                    row_for(
                        &setting::TRANSPARENCY,
                        Some("What shows where video is see-through, as ProRes 4444 can be".into()),
                        Segmented::new("transparency", &fields::TRANSPARENCIES, s.transparency)
                            .on_select(|&v, _, cx| set(&setting::TRANSPARENCY, v, cx)),
                    ),
                ]
                .into_iter()
                .chain((s.transparency == Transparency::Color).then(|| {
                    row(
                        "Color",
                        None,
                        swatches(
                            "transparency-color",
                            &setting::TRANSPARENCY_COLOR,
                            &TRANSPARENCY_COLORS,
                            s.transparency_color,
                        ),
                    )
                }))
                .collect(),
            ),
            group(
                Some("Decoding"),
                vec![
                    row_for(
                        &setting::MAX_RESOLUTION,
                        Some("Lower limits save CPU and memory with many videos".into()),
                        Segmented::new("max-resolution", &fields::RESOLUTIONS, s.max_resolution)
                            .on_select(|&v, _, cx| set(&setting::MAX_RESOLUTION, v, cx)),
                    ),
                    row_for(
                        &setting::HARDWARE_DECODING,
                        Some(
                            if cfg!(target_os = "macos") {
                                "Decode on the GPU with VideoToolbox when it supports the video"
                            } else {
                                "Decode on the GPU with VA-API, NVDEC or VDPAU when one supports the video"
                            }
                            .into(),
                        ),
                        Switch::new("hardware", s.hardware_decoding)
                            .on_toggle(|&on, _, cx| set(&setting::HARDWARE_DECODING, on, cx)),
                    ),
                    row_for(
                        &setting::DEINTERLACE,
                        Some("Video made for TV shown a frame each field, as it moves, without combed lines".into()),
                        Switch::new("deinterlace", s.deinterlace)
                            .on_toggle(|&on, _, cx| set(&setting::DEINTERLACE, on, cx)),
                    ),
                    row_for(
                        &setting::DEBLOCKING,
                        Some("Smooths the edges of the blocks older video shows at low bitrates".into()),
                        Segmented::new("deblocking", &fields::DEBLOCKINGS, s.deblocking)
                            .on_select(|&v, _, cx| set(&setting::DEBLOCKING, v, cx)),
                    ),
                ],
            ),
        ]
    }
}

/// A gamma slider. Gamma is spread evenly by its logarithm, so 1 sits in the
/// middle, and moves in steps of 0.05, so it comes back to exactly 1.
fn gamma_slider(
    view: &mut SettingsView,
    id: &'static str,
    field: &'static Field,
    value: f32,
) -> AnyElement {
    let (low, high) = (GAMMA_RANGE.start().log2(), GAMMA_RANGE.end().log2());
    let position = (value.log2() - low) / (high - low);
    labeled_slider(
        Slider::new(id, position, view.drag(id)).on_change(move |event, _, cx| {
            let gamma = (low + event.value * (high - low)).exp2();
            let gamma = (gamma * 20.0).round() / 20.0;
            slide(field, gamma, event.slide, cx);
        }),
        format!("{value:.2}"),
    )
}
