//! The Video pane: how the picture fits into its block, filters, transparent
//! areas, tone mapping, gamma, and decoding.

use gpui::{AnyElement, App, Context, Window};

use super::form::{Group, Row, group, labeled_slider, row_for, select, set, slide, swatches};
use super::{Pane, SettingsView};
use crate::screens::refresh_rate;
use crate::settings::fields::{Field, setting};
use crate::settings::{GAMMA_RANGE, Settings, TRANSPARENCY_COLORS, Transparency, fields};
use ui::components::{Segmented, Slider, Switch};
use ui::theme::Theme;
use ui::theme::settings::VIDEO_COLOR;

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
        cx: &mut Context<SettingsView>,
    ) -> Vec<Group> {
        vec![
            group(Some("Picture"), picture_rows(s, cx)),
            group(Some("HDR and gamma"), color_rows(view, s, cx)),
            group(Some("Decoding"), decoding_rows(s)),
        ]
    }
}

/// How the picture fills its block, what's done to it on the way, and what
/// shows where it's see-through; and, where a screen can, that it refreshes in
/// step with it.
fn picture_rows(s: &Settings, cx: &App) -> Vec<Row> {
    let match_refresh_rate = refresh_rate::is_possible(cx).then(|| {
        row_for(
            &setting::MATCH_REFRESH_RATE,
            Some("In full screen, the screen refreshes in step with the video".into()),
            Switch::new("match-refresh-rate", s.match_refresh_rate)
                .on_toggle(|&on, _, cx| set(&setting::MATCH_REFRESH_RATE, on, cx)),
        )
        .found_by(["frame rate", "judder", "Hz", "24p"])
    });
    let color = (s.transparency == Transparency::Color).then(|| {
        row_for(
            &setting::TRANSPARENCY_COLOR,
            None,
            swatches(
                "transparency-color",
                &setting::TRANSPARENCY_COLOR,
                &TRANSPARENCY_COLORS,
                s.transparency_color,
            ),
        )
    });
    [
        row_for(
            &setting::VIDEO_FIT,
            None,
            Segmented::new("fit", &fields::FITS, s.video_fit)
                .on_select(|&v, _, cx| set(&setting::VIDEO_FIT, v, cx)),
        )
        .found_by(["scaling"]),
        row_for(
            &setting::UPSCALING,
            Some("Sharp and Nearest keep pixel art in blocks".into()),
            Segmented::new("upscaling", &fields::UPSCALINGS, s.upscaling)
                .on_select(|&v, _, cx| set(&setting::UPSCALING, v, cx)),
        ),
        row_for(
            &setting::DEINTERLACE,
            Some("Removes the combed lines from video made for TV".into()),
            Switch::new("deinterlace", s.deinterlace)
                .on_toggle(|&on, _, cx| set(&setting::DEINTERLACE, on, cx)),
        ),
        row_for(
            &setting::DEBLOCKING,
            Some("Smooths the blocks that show in older video at low bitrates".into()),
            Segmented::new("deblocking", &fields::DEBLOCKINGS, s.deblocking)
                .on_select(|&v, _, cx| set(&setting::DEBLOCKING, v, cx)),
        ),
        row_for(
            &setting::DEBANDING,
            Some("Smooths the bands and patches in flat areas, such as skies".into()),
            Segmented::new("debanding", &fields::DEBANDINGS, s.debanding)
                .on_select(|&v, _, cx| set(&setting::DEBANDING, v, cx)),
        ),
        row_for(
            &setting::TRANSPARENCY,
            Some("What shows where video is see-through".into()),
            Segmented::new("transparency", &fields::TRANSPARENCIES, s.transparency)
                .on_select(|&v, _, cx| set(&setting::TRANSPARENCY, v, cx)),
        )
        .found_by(["ProRes 4444", "alpha"]),
    ]
    .into_iter()
    .chain(color)
    .chain(match_refresh_rate)
    .collect()
}

/// How HDR is tone mapped, and the gamma of each.
fn color_rows(view: &mut SettingsView, s: &Settings, cx: &mut Context<SettingsView>) -> Vec<Row> {
    let [sdr_gamma, hdr_gamma] = s.gamma();
    vec![
        row_for(
            &setting::TONE_MAPPING,
            None,
            select(
                view,
                "tone-mapping",
                &setting::TONE_MAPPING,
                &fields::TONE_MAPPINGS,
                s.tone_mapping,
                cx,
            ),
        ),
        row_for(
            &setting::SDR_GAMMA,
            None,
            gamma_slider(view, "sdr-gamma", &setting::SDR_GAMMA, sdr_gamma),
        ),
        row_for(
            &setting::HDR_GAMMA,
            None,
            gamma_slider(view, "hdr-gamma", &setting::HDR_GAMMA, hdr_gamma),
        )
        .found_by(["HDR10", "HLG", "Dolby Vision"]),
    ]
}

/// How much is decoded, and by what.
fn decoding_rows(s: &Settings) -> Vec<Row> {
    let decoders: &[&str] = if cfg!(target_os = "macos") {
        &["GPU", "VideoToolbox"]
    } else {
        &["GPU", "VA-API", "NVDEC", "VDPAU"]
    };
    vec![
        row_for(
            &setting::MAX_RESOLUTION,
            Some("Lower limits save CPU and memory with many videos".into()),
            Segmented::new("max-resolution", &fields::RESOLUTIONS, s.max_resolution)
                .on_select(|&v, _, cx| set(&setting::MAX_RESOLUTION, v, cx)),
        ),
        row_for(
            &setting::HARDWARE_DECODING,
            None,
            Switch::new("hardware", s.hardware_decoding)
                .on_toggle(|&on, _, cx| set(&setting::HARDWARE_DECODING, on, cx)),
        )
        .found_by(decoders.iter().copied()),
    ]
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

#[cfg(test)]
#[path = "tests/video_view.rs"]
mod tests;
