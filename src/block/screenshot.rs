//! Screenshots: the frame a block shows, saved as a PNG or JPEG file at the
//! video's full resolution, turned, reshaped and cropped as it shows, with
//! the subtitles showing drawn in.
//!
//! The frame is decoded again on its own (`media::still`), since what the
//! block has may be scaled down or on the GPU; a live stream's can't be,
//! so it's the picture the block shows, at the size it plays at. Its
//! subtitles are drawn by gpui's renderer with no window, as the player
//! paints them on the picture as it shows, and laid over it. HDR video is
//! tone mapped, or kept in a 16-bit PNG whose cICP chunk says it is
//! BT.2020 PQ or HLG; subtitles go over it at HDR reference white.
//!
//! The screenshot shortcut and menu item take one of the frame a block
//! shows (`Block::take_screenshot`), and a note says where it went.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result};
use gpui::{
    AppContext as _, Context, OffscreenRenderer, SharedString, TextSystem, Window, WindowTextSystem,
};
use subtitles::Showing;
use subtitles::render::{CueLayout, Places, paint_cues, picture_painter};

use super::block::Block;
use crate::media::framing::{Adjustments, Framing};
use crate::media::hdr::{self, ToneMapping, Transfer};
use crate::media::picture::{self, Look, rows};
use crate::media::still::{self, Still};
use crate::media::{Orientation, Picture, Source};
use crate::settings::{ScreenshotFormat, ScreenshotSettings, Settings, SubtitleStyle};
use crate::time::{Clock, Seconds};
use crate::ui::theme::Theme;

impl Block {
    /// Save the frame showing as a file, in the background, and say where
    /// it went once it's there.
    pub fn take_screenshot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(info) = self.playback.local().info().filter(|info| info.has_video) else {
            self.note("No video", cx);
            return;
        };
        let player = self.playback.local();
        // A live stream can't be opened again where it was.
        let frame = if info.live {
            player.frame().map(Frame::Shown)
        } else {
            info.video_track
                .zip(player.frame_timestamp())
                .map(|(stream, timestamp)| Frame::Decoded {
                    max_short_side: player.max_short_side(),
                    stream,
                    timestamp,
                })
        };
        let (Some(frame), Some(position)) = (frame, player.frame_pts()) else {
            self.note("No picture yet", cx);
            return;
        };
        let settings = cx.global::<Settings>();
        let shots = settings.screenshots.clone();
        let Some(folder) = shots.folder() else {
            self.note("No folder to save screenshots in", cx);
            return;
        };
        let cues = if shots.subtitles {
            self.playback.local().subtitles()
        } else {
            Showing::default()
        };
        let request = Request {
            source: self.playback.local().source().clone(),
            frame,
            position,
            orientation: info.orientation,
            adjustments: self.adjustments,
            tone: self.tone_mapping(),
            subtitles: Subtitles {
                cues,
                style: settings.subtitles.clone(),
                font: Theme::get(window, cx).font,
                text_system: cx.text_system().clone(),
            },
            settings: shots,
            folder,
        };
        let task = cx.background_spawn(async move { take(request) });
        cx.spawn(async move |this, cx| {
            let taken = task.await;
            this.update(cx, |this, cx| match taken {
                Ok(path) => {
                    log::info!("saved a screenshot to {}", path.display());
                    this.note_change(saved(&path), cx);
                }
                Err(err) => {
                    log::warn!("screenshot failed: {err:#}");
                    this.note(format!("Screenshot failed: {err}"), cx);
                }
            })
            .ok();
        })
        .detach();
    }
}

/// Where a screenshot went, as a note says it.
fn saved(path: &Path) -> String {
    match path.parent().and_then(Path::file_name) {
        Some(folder) => format!("Screenshot saved to {}", folder.to_string_lossy()),
        None => "Screenshot saved".to_owned(),
    }
}

/// What to save, gathered on the UI thread.
pub struct Request {
    pub source: Source,
    pub frame: Frame,
    /// When it shows, in seconds, for the file's name.
    pub position: f64,
    /// How the file says to turn the picture, and how it was adjusted.
    pub orientation: Orientation,
    pub adjustments: Adjustments,
    /// How HDR is tone mapped, as the block does.
    pub tone: ToneMapping,
    pub subtitles: Subtitles,
    pub settings: ScreenshotSettings,
    pub folder: PathBuf,
}

/// The subtitles showing, to draw over the frame.
pub struct Subtitles {
    pub cues: Showing,
    /// How their text looks, and the font when the style names none.
    pub style: SubtitleStyle,
    pub font: SharedString,
    /// What their text is laid out with.
    pub text_system: Arc<TextSystem>,
}

/// The frame to save.
pub enum Frame {
    /// Decoded again from the file: its video track, by stream index, and
    /// when it shows, in the stream's time base. A stream is opened with
    /// the resolution limit it was opened with, its playlist cut down to
    /// the variant playing.
    Decoded {
        max_short_side: Option<u32>,
        stream: usize,
        timestamp: i64,
    },
    /// The picture the block shows: a live stream's.
    Shown(Picture),
}

/// Decode the frame, draw it as it shows, HDR tone mapped as the block
/// does, and save it. The file written.
pub fn take(request: Request) -> Result<PathBuf> {
    let look = Look {
        gamma: [picture::gamma(false), picture::gamma(true)],
        tone: request.tone,
    };
    picture::looking(look, || drawn_and_saved(&request))
}

fn drawn_and_saved(request: &Request) -> Result<PathBuf> {
    let settings = &request.settings;
    let still = match &request.frame {
        &Frame::Decoded {
            max_short_side,
            stream,
            timestamp,
        } => still::grab(
            &request.source,
            max_short_side,
            stream,
            timestamp,
            settings.keeps_hdr(),
        )?,
        Frame::Shown(picture) => still::shown(picture, settings.keeps_hdr())?,
    };
    let canvas = Canvas::from(still);
    let framing = Framing::new(
        (canvas.width as u32, canvas.height as u32),
        request.orientation,
        &request.adjustments,
    )
    .context("the picture has no size")?;
    let mut canvas = canvas.framed(&framing);
    let size = (canvas.width, canvas.height);
    if let Some(subtitles) = request.subtitles.drawn(&framing, size)? {
        canvas.lay_over(&subtitles);
    }

    // Video with alpha is saved as PNG, which keeps it, whatever's picked.
    let settings = ScreenshotSettings {
        format: settings.format_for(canvas.alpha.is_some()),
        ..settings.clone()
    };
    let bytes = canvas.encode(&settings)?;
    let name = file_name(&request.source.name(), request.position);
    save(&request.folder, &name, settings.format.extension(), &bytes)
}

/// `still` as a file in the format `settings` asks for, turned as its file
/// says, `orientation`: a screenshot without subtitles, as `plays
/// screenshot` takes one. A JPEG of video with alpha is laid over black.
pub fn encoded(
    still: Still,
    orientation: Orientation,
    settings: &ScreenshotSettings,
) -> Result<Vec<u8>> {
    let canvas = Canvas::from(still);
    let framing = Framing::new(
        (canvas.width as u32, canvas.height as u32),
        orientation,
        &Adjustments::default(),
    )
    .context("the picture has no size")?;
    canvas.framed(&framing).encode(settings)
}

impl Subtitles {
    /// What shows, as the player paints it on a picture `width` × `height`
    /// shown as `framing` says, drawn by gpui's renderer: row by row, each
    /// pixel's color in sRGB premultiplied by its alpha. None when nothing
    /// shows. The renderer is made for it, then let go with its texture,
    /// as big as the picture.
    fn drawn(
        &self,
        framing: &Framing,
        (width, height): (usize, usize),
    ) -> Result<Option<Vec<[f32; 4]>>> {
        let cues = &self.cues;
        if cues
            .iter()
            .all(|cue| cue.texts.is_empty() && cue.bitmaps.is_empty())
        {
            return Ok(None);
        }
        let mut renderer = OffscreenRenderer::new().context("no GPU to draw subtitles with")?;
        let text_system = &self.text_system;
        let size = (width as u32, height as u32);
        let mut painter = picture_painter(&renderer, text_system.clone(), size);
        paint_cues(
            CueLayout {
                cues,
                style: &self.style,
                font: &self.font,
                framing: Some(framing),
                places: &mut Places::default(),
                text_system: &WindowTextSystem::new(text_system.clone()),
            },
            &mut painter,
        );
        renderer.render(painter)?;
        let mut pixels = Vec::new();
        renderer.read(&mut pixels);
        Ok(Some(pixels))
    }
}

/// The name a screenshot is saved as, without its extension: the file's
/// own and where in it, `movie 01-23-45.678`.
pub fn file_name(media: &str, position: f64) -> String {
    let stem = Path::new(media)
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stem: String = stem
        .chars()
        .map(|c| {
            if c.is_control() || r#"/\:*?"<>|"#.contains(c) {
                '-'
            } else {
                c
            }
        })
        .collect();
    let stem = stem.trim();
    let stem = if stem.is_empty() { "Plays" } else { stem };
    let Clock {
        hours,
        minutes,
        seconds,
        fraction,
    } = Seconds(position).clock(3);
    format!("{stem} {hours:02}-{minutes:02}-{seconds:02}.{fraction:03}")
}

/// Write `bytes` to `name.extension` in `folder`, or `name 2.extension`
/// and so on if that is taken, never replacing a file.
pub fn save(folder: &Path, name: &str, extension: &str, bytes: &[u8]) -> Result<PathBuf> {
    fs::create_dir_all(folder)
        .with_context(|| format!("can't make the folder {}", folder.display()))?;
    for n in 1.. {
        let file = match n {
            1 => format!("{name}.{extension}"),
            n => format!("{name} {n}.{extension}"),
        };
        let path = folder.join(file);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => {
                let written = write_all(file, bytes);
                if written.is_err() {
                    let _ = fs::remove_file(&path);
                }
                written.with_context(|| format!("can't write {}", path.display()))?;
                return Ok(path);
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(err).with_context(|| format!("can't write to {}", folder.display()));
            }
        }
    }
    unreachable!("some name is free")
}

fn write_all(file: File, bytes: &[u8]) -> io::Result<()> {
    let mut writer = BufWriter::new(file);
    writer.write_all(bytes)?;
    writer.flush()
}

/// A picture being drawn on: RGB, 16 bits a sample, in sRGB or an HDR
/// signal, and its alpha if it has one.
pub(crate) struct Canvas {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) pixels: Vec<[u16; 3]>,
    /// How opaque each pixel is, 16 bits, its color not multiplied by it:
    /// `None` for an opaque picture.
    pub(crate) alpha: Option<Vec<u16>>,
    hdr: Option<Transfer>,
}

impl From<Still> for Canvas {
    fn from(still: Still) -> Self {
        Self {
            width: still.width as usize,
            height: still.height as usize,
            pixels: still.pixels,
            alpha: still.alpha,
            hdr: still.hdr,
        }
    }
}

impl Canvas {
    /// The picture as it shows: turned, reshaped and cropped.
    fn framed(self, framing: &Framing) -> Self {
        let content = framing.content();
        let width = (framing.size.0.round() as usize).max(1);
        let height = (framing.size.1.round() as usize).max(1);
        let untouched = [content.origin, content.across, content.down]
            .concat()
            .iter()
            .zip([0.0, 0.0, 1.0, 0.0, 0.0, 1.0])
            .all(|(a, b)| (a - b).abs() < 1e-6);
        if untouched && (width, height) == (self.width, self.height) {
            return self;
        }
        let (source_width, source_height) = (self.width, self.height);
        // Where each of the framed picture's pixels is in this one's.
        let at = |x: usize, y: usize| {
            let (u, v) = (
                (x as f32 + 0.5) / width as f32,
                (y as f32 + 0.5) / height as f32,
            );
            let sx = content.origin[0] + u * content.across[0] + v * content.down[0];
            let sy = content.origin[1] + u * content.across[1] + v * content.down[1];
            (
                sx * source_width as f32 - 0.5,
                sy * source_height as f32 - 0.5,
            )
        };
        let source = &self.pixels;
        let Some(alpha) = &self.alpha else {
            let pixels = rows(width, height, |y, out| {
                for (x, out) in out.iter_mut().enumerate() {
                    let (sx, sy) = at(x, y);
                    let sample = bilinear(sx, sy, source_width, source_height, |x, y| {
                        source[y * source_width + x].map(f32::from)
                    });
                    *out = sample.map(|c| c.round() as u16);
                }
            });
            return Self {
                width,
                height,
                pixels,
                alpha: None,
                hdr: self.hdr,
            };
        };
        // Colors are mixed multiplied by their alpha, so a clear pixel's
        // color, whatever it is, doesn't run into its neighbors'.
        let sampled = rows(width, height, |y, out: &mut [[u16; 4]]| {
            for (x, out) in out.iter_mut().enumerate() {
                let (sx, sy) = at(x, y);
                let [red, green, blue, opacity] =
                    bilinear(sx, sy, source_width, source_height, |x, y| {
                        let at = y * source_width + x;
                        let opacity = f32::from(alpha[at]);
                        let [r, g, b] = source[at].map(|c| f32::from(c) * opacity / 65535.0);
                        [r, g, b, opacity]
                    });
                let straight = |c: f32| {
                    if opacity > 0.0 {
                        (c * 65535.0 / opacity).round().min(65535.0) as u16
                    } else {
                        0
                    }
                };
                *out = [
                    straight(red),
                    straight(green),
                    straight(blue),
                    opacity.round() as u16,
                ];
            }
        });
        Self {
            width,
            height,
            pixels: sampled.iter().map(|&[r, g, b, _]| [r, g, b]).collect(),
            alpha: Some(sampled.iter().map(|pixel| pixel[3]).collect()),
            hdr: self.hdr,
        }
    }

    /// The canvas as a file in the format asked for.
    fn encode(&self, settings: &ScreenshotSettings) -> Result<Vec<u8>> {
        let (width, height) = (self.width as u32, self.height as u32);
        let mut bytes = Vec::new();
        let color = if self.alpha.is_some() {
            png::ColorType::Rgba
        } else {
            png::ColorType::Rgb
        };
        match (settings.format, self.hdr) {
            (ScreenshotFormat::Png, Some(transfer)) => {
                let mut encoder = png::Encoder::new(&mut bytes, width, height);
                encoder.set_color(color);
                encoder.set_depth(png::BitDepth::Sixteen);
                let mut writer = encoder.write_header()?;
                // BT.2020 primaries, PQ (16) or HLG (18), RGB, full range.
                let transfer = match transfer {
                    Transfer::Pq => 16,
                    Transfer::Hlg => 18,
                };
                writer.write_chunk(png::chunk::cICP, &[9, transfer, 0, 1])?;
                let samples: Vec<u8> = self
                    .samples()
                    .flat_map(|samples| samples.flat_map(u16::to_be_bytes))
                    .collect();
                writer.write_image_data(&samples)?;
                writer.finish()?;
            }
            (ScreenshotFormat::Png, None) => {
                let mut encoder = png::Encoder::new(&mut bytes, width, height);
                encoder.set_color(color);
                encoder.set_depth(png::BitDepth::Eight);
                encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
                let mut writer = encoder.write_header()?;
                let samples: Vec<u8> = self
                    .samples()
                    .flat_map(|samples| samples.map(to_8_bits))
                    .collect();
                writer.write_image_data(&samples)?;
                writer.finish()?;
            }
            (ScreenshotFormat::Jpeg, _) => {
                image::codecs::jpeg::JpegEncoder::new_with_quality(
                    &mut bytes,
                    settings.jpeg_quality(),
                )
                .encode(
                    &self.rgb8(),
                    width,
                    height,
                    image::ExtendedColorType::Rgb8,
                )?;
            }
        }
        Ok(bytes)
    }

    /// Each pixel's samples, red, green, blue and its alpha if it has one.
    fn samples(&self) -> impl Iterator<Item = impl Iterator<Item = u16>> {
        self.pixels.iter().enumerate().map(|(at, pixel)| {
            let alpha = self.alpha.as_ref().map(|alpha| alpha[at]);
            pixel.iter().copied().chain(alpha)
        })
    }

    /// 8-bit RGB, laid over black where the picture has alpha.
    fn rgb8(&self) -> Vec<u8> {
        self.pixels
            .iter()
            .enumerate()
            .flat_map(|(at, pixel)| {
                let alpha = self
                    .alpha
                    .as_ref()
                    .map_or(65535, |alpha| u32::from(alpha[at]));
                pixel.map(|sample| to_8_bits((u32::from(sample) * alpha / 65535) as u16))
            })
            .collect()
    }

    /// Lay `overlay`, as big as the canvas, over it: row by row, each
    /// pixel's color in sRGB premultiplied by its alpha, laid over the
    /// canvas's pixel in its signal.
    fn lay_over(&mut self, overlay: &[[f32; 4]]) {
        for (at, &[red, green, blue, alpha]) in overlay.iter().enumerate() {
            if alpha <= 0.0 {
                continue;
            }
            let srgb = [red, green, blue].map(|sample| (sample / alpha).clamp(0.0, 1.0));
            let signal = self.signal(srgb);
            self.blend(at % self.width, at / self.width, signal, alpha);
        }
    }

    /// An sRGB color in this canvas's signal.
    fn signal(&self, srgb: [f32; 3]) -> [f32; 3] {
        match self.hdr {
            None => srgb,
            Some(transfer) => hdr::sdr_to_hdr(srgb, transfer),
        }
    }

    /// Lay `signal` over the pixel at `x`, `y` with `alpha`: where the
    /// picture has alpha, over as much of the pixel as shows.
    fn blend(&mut self, x: usize, y: usize, signal: [f32; 3], alpha: f32) {
        if alpha <= 0.0 {
            return;
        }
        let alpha = alpha.min(1.0);
        let at = y * self.width + x;
        let below = self
            .alpha
            .as_ref()
            .map_or(1.0, |opacity| f32::from(opacity[at]) / 65535.0);
        let opacity = alpha + below * (1.0 - alpha);
        let pixel = &mut self.pixels[at];
        for (sample, signal) in pixel.iter_mut().zip(signal) {
            let base = f32::from(*sample) / 65535.0;
            let mixed = (signal * alpha + base * below * (1.0 - alpha)) / opacity;
            *sample = (mixed.clamp(0.0, 1.0) * 65535.0).round() as u16;
        }
        if let Some(opacity_of) = &mut self.alpha {
            opacity_of[at] = (opacity * 65535.0).round() as u16;
        }
    }
}

/// A 16-bit sample in 8 bits, rounded.
fn to_8_bits(sample: u16) -> u8 {
    ((u32::from(sample) * 255 + 32767) / 65535) as u8
}

/// The pixel at `x`, `y` of a picture `width` × `height`, between its
/// pixels' centers, as `pixel` gives them.
fn bilinear<const N: usize>(
    x: f32,
    y: f32,
    width: usize,
    height: usize,
    pixel: impl Fn(usize, usize) -> [f32; N],
) -> [f32; N] {
    let x = x.clamp(0.0, (width - 1) as f32);
    let y = y.clamp(0.0, (height - 1) as f32);
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(width - 1), (y0 + 1).min(height - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let [a, b, c, d] = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].map(|(x, y)| pixel(x, y));
    std::array::from_fn(|i| {
        let top = a[i] + (b[i] - a[i]) * fx;
        let bottom = c[i] + (d[i] - c[i]) * fx;
        top + (bottom - top) * fy
    })
}

#[cfg(test)]
#[path = "tests/screenshot.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/screenshot_hardware.rs"]
mod hardware;

#[cfg(test)]
#[path = "tests/screenshot_samples.rs"]
mod samples;
