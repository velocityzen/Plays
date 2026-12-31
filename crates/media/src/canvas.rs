//! A picture that can be reshaped, drawn on and saved, such as a screenshot.
//!
//! A [`Canvas`] can be turned, reshaped and cropped in the same way as the
//! video on the screen. An overlay, such as subtitles, can be drawn over it.
//! The result is encoded as a PNG or JPEG file.
//!
//! An HDR picture keeps its HDR signal. It is saved as a 16-bit PNG file, with
//! a `cICP` chunk that marks its color as BT.2020 with PQ or HLG. White in an
//! overlay gets the brightness of the HDR reference white.

use anyhow::Result;
use gpui::Content;

use super::framing::Framing;
use super::hdr::{self, ToneMapper, Transfer};
use super::picture::{Look, rows};
use super::sphere::sampled;
use super::still::Still;

/// The file format for a canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    /// PNG with alpha. It has 8 bits per sample in sRGB, or 16 bits per sample
    /// for an HDR signal.
    Png,
    /// JPEG with a quality of up to 100. Transparent parts are drawn over
    /// black.
    ///
    /// An HDR picture is converted to SDR. Use PNG to keep HDR.
    Jpeg(u8),
}

/// A picture that can be reshaped, drawn on and encoded.
///
/// It has 16-bit RGB samples in sRGB or an HDR signal, with optional alpha.
pub struct Canvas {
    /// The width in pixels.
    pub width: usize,
    /// The height in pixels.
    pub height: usize,
    /// The red, green and blue samples of each pixel, row by row from the top.
    pub pixels: Vec<[u16; 3]>,
    /// The opacity of each pixel, from 0 to 65535, or `None` for an opaque
    /// picture.
    ///
    /// The samples in `pixels` are not multiplied by it.
    pub alpha: Option<Vec<u16>>,
    /// The transfer function of an HDR signal in BT.2020, or `None` for sRGB.
    pub hdr: Option<Transfer>,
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
    /// Returns the picture as `framing` shows it: turned, reshaped and
    /// cropped.
    pub fn framed(self, framing: &Framing) -> Self {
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
        self.taken(width, height, |x, y| Taken::whole(at(x, y)))
    }

    /// Returns the view into the sphere that the picture covers, as `content`
    /// says, `width` by `height` pixels large.
    ///
    /// Black shows where the picture does not cover the sphere.
    pub fn viewed(self, content: &Content, (width, height): (usize, usize)) -> Self {
        let part = content.part;
        let size = [self.width as f32, self.height as f32];
        let length = |[x, y]: [f32; 2]| (x * size[0]).hypot(y * size[1]).max(1.0);
        let texels = [length(part.across), length(part.down)];
        // Where a point of the picture that covers the sphere is in this one.
        let within = |[u, v]: [f32; 2]| {
            let along = |i: usize| part.origin[i] + u * part.across[i] + v * part.down[i];
            (along(0) * size[0] - 0.5, along(1) * size[1] - 0.5)
        };
        self.taken(width, height, |x, y| {
            let unit = [
                (x as f32 + 0.5) / width as f32,
                (y as f32 + 0.5) / height as f32,
            ];
            let found = sampled(&content.sphere, unit, texels);
            Taken {
                at: within(found.position),
                beyond: (found.mixed > 0.0).then(|| (within(found.beyond), found.mixed)),
                shown: found.shown,
            }
        })
    }

    /// A picture `width` by `height` pixels large, whose pixels are taken from
    /// this one's as `at` says.
    fn taken(
        &self,
        width: usize,
        height: usize,
        at: impl Fn(usize, usize) -> Taken + Sync,
    ) -> Self {
        let (source_width, source_height) = (self.width, self.height);
        let source = &self.pixels;
        let Some(alpha) = &self.alpha else {
            let pixels = rows(width, height, |y, out| {
                for (x, out) in out.iter_mut().enumerate() {
                    let sample = at(x, y).mixed([0.0; 3], |sx, sy| {
                        bilinear(sx, sy, source_width, source_height, |x, y| {
                            source[y * source_width + x].map(f32::from)
                        })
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
                let black = [0.0, 0.0, 0.0, 65535.0];
                let [red, green, blue, opacity] = at(x, y).mixed(black, |sx, sy| {
                    bilinear(sx, sy, source_width, source_height, |x, y| {
                        let at = y * source_width + x;
                        let opacity = f32::from(alpha[at]);
                        let [r, g, b] = source[at].map(|c| f32::from(c) * opacity / 65535.0);
                        [r, g, b, opacity]
                    })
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

    /// Returns the canvas as the content of an image file.
    ///
    /// `look` is the gamma and the tone mapping for an HDR picture in a JPEG
    /// file, which is converted to SDR.
    ///
    /// # Errors
    ///
    /// Returns an error if the format cannot store the picture, for example
    /// because it is too large.
    pub fn encode(&self, encoding: Encoding, look: Look) -> Result<Vec<u8>> {
        let (width, height) = (self.width as u32, self.height as u32);
        let mut bytes = Vec::new();
        let color = if self.alpha.is_some() {
            png::ColorType::Rgba
        } else {
            png::ColorType::Rgb
        };
        match (encoding, self.hdr) {
            (Encoding::Png, Some(transfer)) => {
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
            (Encoding::Png, None) => {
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
            (Encoding::Jpeg(quality), _) => {
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, quality).encode(
                    &self.rgb8(look),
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

    /// 8-bit RGB, laid over black where the picture has alpha, an HDR signal
    /// fitted to SDR as `look` says.
    fn rgb8(&self, look: Look) -> Vec<u8> {
        if let Some(transfer) = self.hdr {
            return self.fitted_rgb8(transfer, look);
        }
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

    /// As `rgb8`, of a signal of `transfer`.
    fn fitted_rgb8(&self, transfer: Transfer, look: Look) -> Vec<u8> {
        let mut mapper = ToneMapper::new(transfer);
        mapper.set_gamma(look.gamma_of(true));
        mapper.set_tone_curve(look.tone.curve);
        let rgb48: Vec<u8> = (self.pixels.iter().flatten())
            .flat_map(|sample| sample.to_le_bytes())
            .collect();
        let bgra = hdr::tone_mapped(&mut mapper, &rgb48, self.width * 6, self.width, self.height);
        let (pixels, _) = bgra.as_chunks::<4>();
        pixels
            .iter()
            .enumerate()
            .flat_map(|(at, &[blue, green, red, _])| {
                let alpha = self
                    .alpha
                    .as_ref()
                    .map_or(65535, |alpha| u32::from(alpha[at]));
                [red, green, blue].map(|c| ((u32::from(c) * alpha + 32767) / 65535) as u8)
            })
            .collect()
    }

    /// Draws `overlay` over the canvas.
    ///
    /// The overlay must have the size of the canvas, with its pixels row by
    /// row from the top. Each pixel is red, green, blue and alpha, from 0 to
    /// 1. The colors are in sRGB and are already multiplied by alpha.
    pub fn lay_over(&mut self, overlay: &[[f32; 4]]) {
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

/// Where a pixel of a picture is taken from in another one.
struct Taken {
    /// The place, in pixels from the middle of the first one.
    at: (f32, f32),
    /// A second place, and how much of it mixes in.
    beyond: Option<((f32, f32), f32)>,
    /// Whether it's in the other picture at all.
    shown: bool,
}

impl Taken {
    /// As it is at `at`.
    fn whole(at: (f32, f32)) -> Self {
        Self {
            at,
            beyond: None,
            shown: true,
        }
    }

    /// The pixel, as `pixel` gives the other picture's, or `outside` it.
    fn mixed<const N: usize>(
        &self,
        outside: [f32; N],
        pixel: impl Fn(f32, f32) -> [f32; N],
    ) -> [f32; N] {
        if !self.shown {
            return outside;
        }
        let here = pixel(self.at.0, self.at.1);
        let Some(((x, y), part)) = self.beyond else {
            return here;
        };
        let there = pixel(x, y);
        std::array::from_fn(|i| here[i] + (there[i] - here[i]) * part)
    }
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
#[path = "tests/canvas.rs"]
pub mod tests;
