//! Screenshots of the frame that a block shows, saved as PNG or JPEG files, or
//! copied to the clipboard as PNG.
//!
//! A screenshot has the full resolution of the video. It is deinterlaced,
//! deblocked, debanded, rotated, shaped and cropped as the block shows it, and it
//! includes the subtitles.
//!
//! The frame is decoded again for this (`media::still`), because the frame in
//! the block can be scaled down or can be on the GPU. A live stream cannot be
//! decoded again, so its screenshot is the picture in the block, at that size.
//! The renderer of gpui draws the subtitles without a window, exactly as the
//! player draws them.
//!
//! HDR video is tone mapped, or it stays HDR in a 16-bit PNG. That file has a
//! cICP chunk, which marks its colors as BT.2020 with PQ or HLG. Subtitles
//! then have the brightness of HDR reference white.
//!
//! The shortcuts and the menu items call `Block::take_screenshot` and
//! `Block::copy_screenshot`. A note says where the file is, or that the
//! screenshot is copied.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result};
use futures::channel::oneshot;
use gpui::{
    App, AppContext as _, Context, Image, ImageFormat, OffscreenRenderer, SharedString, TextSystem,
    Window, WindowTextSystem,
};
use hdr::ActiveArea;
use subtitles::Showing;
use subtitles::render::{CueLayout, Places, paint_cues, picture_painter};

use super::Block;
use crate::settings::{ScreenshotFormat, ScreenshotSettings, Settings, SubtitleStyle};
use crate::time::{Clock, Seconds};
use media::canvas::{Canvas, Encoding};
use media::framing::{Adjustments, Framing};
use media::hdr::ToneMapping;
use media::picture::{self, Look};
use media::still::{self, Filtering, Still};
use media::{Orientation, Picture, Source};
use ui::theme::Theme;

impl Block {
    /// Saves the current frame as a file in the background. A note says where
    /// the file is, or what went wrong.
    ///
    /// Returns a channel that gets the path of the file, or what went wrong.
    /// The file is saved even if nothing waits for it.
    pub fn take_screenshot(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> oneshot::Receiver<Result<PathBuf, String>> {
        let (tell, told) = oneshot::channel();
        let asked = self.screenshot(window, cx).and_then(|request| {
            let folder = request.settings.folder();
            Ok((request, folder.ok_or("No folder to save screenshots in")?))
        });
        let (request, folder) = match asked {
            Ok(asked) => asked,
            Err(why) => {
                self.note(why, cx);
                tell.send(Err(why.to_owned())).ok();
                return told;
            }
        };
        let task = cx.background_spawn(async move { take(&request, &folder) });
        cx.spawn(async move |this, cx| {
            let taken = task.await;
            let result = match &taken {
                Ok(path) => Ok(path.clone()),
                Err(err) => Err(format!("{err:#}")),
            };
            this.update(cx, |this, cx| match taken {
                Ok(path) => {
                    log::info!("saved a screenshot to {}", path.display());
                    this.note_change(saved(&path), cx);
                }
                Err(err) => this.note_failure(&err, cx),
            })
            .ok();
            tell.send(result).ok();
        })
        .detach();
        told
    }

    /// Copies the current frame to the clipboard as a PNG in the background,
    /// without a file. A note says that it is copied, or what went wrong.
    ///
    /// If the one before is not copied yet, it is not copied at all, so the
    /// clipboard has the last one.
    pub fn copy_screenshot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let request = match self.screenshot(window, cx) {
            Ok(request) => request,
            Err(why) => return self.note(why, cx),
        };
        let promise = match cx.promise_to_clipboard(ImageFormat::Png) {
            Ok(promise) => promise,
            Err(err) => return self.note_failure(&err, cx),
        };
        let task = cx.background_spawn(async move { png(&request) });
        self.copying = Some(cx.spawn(async move |this, cx| {
            let copied = task.await;
            this.update(cx, |this, cx| match copied {
                Ok(image) => {
                    log::info!("copied a screenshot of {} bytes", image.bytes.len());
                    promise.keep(image);
                    this.note_change("Screenshot copied", cx);
                }
                Err(err) => this.note_failure(&err, cx),
            })
            .ok();
        }));
    }

    /// Logs that a screenshot failed with `err`, and shows it as a note.
    fn note_failure(&mut self, err: &anyhow::Error, cx: &mut Context<Self>) {
        log::warn!("screenshot failed: {err:#}");
        self.note(format!("Screenshot failed: {err}"), cx);
    }

    /// Returns what a screenshot of the current frame needs, or why there can
    /// be none.
    fn screenshot(&self, window: &Window, cx: &App) -> Result<Request, &'static str> {
        let info = self.playback.local().info().filter(|info| info.has_video);
        let info = info.ok_or("No video")?;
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
                    filtering: Filtering {
                        filters: self.filters(),
                        second_field: player.shows_second_field(),
                    },
                })
        };
        let shown = frame.zip(player.frame_pts());
        let (frame, position) = shown.ok_or("No picture yet")?;
        let settings = cx.global::<Settings>();
        let shots = settings.screenshots.clone();
        let cues = if shots.subtitles {
            self.playback.local().subtitles()
        } else {
            Showing::default()
        };
        Ok(Request {
            source: self.playback.local().source().clone(),
            frame,
            position,
            orientation: info.orientation,
            adjustments: self.adjustments,
            bars: self
                .playback
                .local()
                .frame()
                .and_then(|frame| frame.active_area()),
            tone: self.tone_mapping(),
            subtitles: Subtitles {
                cues,
                style: settings.subtitles.clone(),
                font: Theme::get(window, cx).font,
                text_system: cx.text_system().clone(),
            },
            settings: shots,
        })
    }
}

/// Where a screenshot went, as a note says it.
fn saved(path: &Path) -> String {
    match path.parent().and_then(Path::file_name) {
        Some(folder) => format!("Screenshot saved to {}", folder.to_string_lossy()),
        None => "Screenshot saved".to_owned(),
    }
}

/// A description of the screenshot to take. The UI thread makes it, so that a
/// background thread can do the work.
pub struct Request {
    pub source: Source,
    pub frame: Frame,
    /// The time of the frame in seconds. It is part of the file name.
    pub position: f64,
    /// The rotation that the file asks for. `adjustments` are the changes that
    /// the user made.
    pub orientation: Orientation,
    pub adjustments: Adjustments,
    /// The part of the frame that the picture fills, if Dolby Vision data says
    /// that the shot has black bars.
    ///
    /// If the crop cuts the bars, it uses this area.
    pub bars: Option<ActiveArea>,
    /// How HDR is tone mapped. This is the same as in the block.
    pub tone: ToneMapping,
    pub subtitles: Subtitles,
    pub settings: ScreenshotSettings,
}

/// The subtitles to draw over the frame.
pub struct Subtitles {
    pub cues: Showing,
    /// The look of the text. `font` is the font to use if the style does not
    /// name one.
    pub style: SubtitleStyle,
    pub font: SharedString,
    /// The text system that lays out the text.
    pub text_system: Arc<TextSystem>,
}

/// The frame of a screenshot.
pub enum Frame {
    /// A frame to decode again from the source.
    ///
    /// `stream` is the index of the video stream, and `timestamp` is the time
    /// of the frame in the time base of that stream. `max_short_side` is the
    /// resolution limit that the source was opened with. It selects the same
    /// variant of a network stream. `filtering` is how the block filters the
    /// frame.
    Decoded {
        max_short_side: Option<u32>,
        stream: usize,
        timestamp: i64,
        filtering: Filtering,
    },
    /// The picture that the block shows. This is for live streams.
    Shown(Picture),
}

/// Decodes the frame, draws it as the block shows it, and saves it in
/// `folder`. Returns the path of the file.
pub fn take(request: &Request, folder: &Path) -> Result<PathBuf> {
    let canvas = drawn(request)?;
    // Video with alpha is saved as PNG, which keeps it, whatever's picked.
    let settings = ScreenshotSettings {
        format: request.settings.format_for(canvas.alpha.is_some()),
        ..request.settings.clone()
    };
    let bytes = canvas.encode(encoding(&settings))?;
    let name = file_name(&request.source.name(), request.position);
    save(folder, &name, settings.format.extension(), &bytes)
}

/// Decodes the frame, and draws it as the block shows it, as a PNG for the
/// clipboard.
///
/// It is a PNG also if screenshots are saved as JPEG, because each program
/// that takes a picture from the clipboard takes a PNG.
pub fn png(request: &Request) -> Result<Image> {
    let bytes = drawn(request)?.encode(Encoding::Png)?;
    Ok(Image::from_bytes(ImageFormat::Png, bytes))
}

/// Decodes the frame, and draws it as the block shows it.
fn drawn(request: &Request) -> Result<Canvas> {
    let look = Look {
        gamma: [picture::gamma(false), picture::gamma(true)],
        tone: request.tone,
    };
    picture::with_look(look, || drawn_as_set(request))
}

/// Draws the frame with the look that is set now, as [`drawn`] sets it.
fn drawn_as_set(request: &Request) -> Result<Canvas> {
    let settings = &request.settings;
    let still = match &request.frame {
        &Frame::Decoded {
            max_short_side,
            stream,
            timestamp,
            filtering,
        } => still::grab(
            &request.source,
            max_short_side,
            stream,
            timestamp,
            filtering,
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
    .context("the picture has no size")?
    .with_bars(request.bars);
    let mut canvas = canvas.framed(&framing);
    let size = (canvas.width, canvas.height);
    if let Some(subtitles) = request.subtitles.drawn(&framing, size)? {
        canvas.lay_over(&subtitles);
    }
    Ok(canvas)
}

/// Encodes `still` in the format of `settings`, without subtitles. The command
/// `plays screenshot` uses it.
///
/// `orientation` is the rotation that the file asks for. A JPEG has no
/// transparency, so transparent parts of the video become black.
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
    canvas.framed(&framing).encode(encoding(settings))
}

/// What `settings` say a screenshot is encoded as.
fn encoding(settings: &ScreenshotSettings) -> Encoding {
    match settings.format {
        ScreenshotFormat::Png => Encoding::Png,
        ScreenshotFormat::Jpeg => Encoding::Jpeg(settings.jpeg_quality()),
    }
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
                controls_top: None,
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

/// Returns the name for a screenshot, without an extension, such as `movie
/// 01-23-45.678`.
///
/// It has the name of the media and the position in it. Characters that are
/// not valid in file names become `-`.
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

/// Writes `bytes` to the file `name.extension` in `folder`, and returns its
/// path.
///
/// The function creates the folder if necessary. It never replaces a file. If
/// the name is taken, it uses `name 2.extension`, and so on.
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

#[cfg(test)]
#[path = "tests/screenshot.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/screenshot_hardware.rs"]
mod hardware;

#[cfg(test)]
#[path = "tests/screenshot_samples.rs"]
mod samples;
