//! Reads the time expressions of TTML.
//!
//! A time is a clock time, such as `00:01:02.5` or `00:01:02:12` with frames,
//! or an offset, such as `2.5s`, `90f` or `10000000t`.

use super::xml::{Attributes, Namespace};

/// The rates at which a document counts frames and ticks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rates {
    /// Frames in a second. The default is 30.
    pub frames: f64,
    /// Sub-frames in a frame. The default is 1.
    pub sub_frames: f64,
    /// Ticks in a second. The default is 1.
    pub ticks: f64,
}

impl Default for Rates {
    fn default() -> Self {
        Self {
            frames: 30.0,
            sub_frames: 1.0,
            ticks: 1.0,
        }
    }
}

impl Rates {
    /// Reads the rates from the attributes of the root element.
    ///
    /// If the document gives a frame rate but no tick rate, there is one tick
    /// for each sub-frame.
    pub fn of(root: &Attributes<'_, '_>) -> Self {
        let parameter = |name| root.get(Namespace::Parameter, name);
        let positive = |name| {
            parameter(name)
                .and_then(|value| value.trim().parse::<f64>().ok())
                .filter(|rate| rate.is_finite() && *rate > 0.0)
        };
        let frame_rate = positive("frameRate");
        let multiplier = parameter("frameRateMultiplier")
            .and_then(|value| {
                let mut parts = value.split_ascii_whitespace().map(str::parse::<f64>);
                let (Some(Ok(numerator)), Some(Ok(denominator))) = (parts.next(), parts.next())
                else {
                    return None;
                };
                Some(numerator / denominator)
            })
            .filter(|multiplier| multiplier.is_finite() && *multiplier > 0.0)
            .unwrap_or(1.0);
        let defaults = Self::default();
        let frames = frame_rate.unwrap_or(defaults.frames) * multiplier;
        let sub_frames = positive("subFrameRate").unwrap_or(defaults.sub_frames);
        let ticks = positive("tickRate").unwrap_or(match frame_rate {
            Some(_) => frames * sub_frames,
            None => defaults.ticks,
        });
        Self {
            frames,
            sub_frames,
            ticks,
        }
    }

    /// Converts a time expression to seconds.
    ///
    /// Returns `None` if the expression is not valid.
    pub fn seconds(&self, expression: &str) -> Option<f64> {
        let expression = expression.trim();
        let seconds = if expression.contains(':') {
            self.clock(expression)?
        } else {
            self.offset(expression)?
        };
        seconds.is_finite().then_some(seconds)
    }

    /// A clock time: hours, minutes and seconds, the last with a fraction
    /// or followed by frames, and they by sub-frames.
    fn clock(&self, expression: &str) -> Option<f64> {
        let mut parts = expression.split(':');
        let hours = digits(parts.next()?)?;
        let minutes = digits(parts.next()?)?;
        let seconds = parts.next()?;
        let frames = parts.next();
        if parts.next().is_some() || minutes >= 60.0 {
            return None;
        }
        let (whole, fraction) = match seconds.split_once('.') {
            Some((whole, fraction)) if frames.is_none() => (whole, Some(fraction)),
            Some(_) => return None,
            None => (seconds, None),
        };
        let mut time = hours * 3600.0 + minutes * 60.0 + digits(whole)?;
        if let Some(fraction) = fraction {
            time += digits(fraction)? / 10_f64.powi(i32::try_from(fraction.len()).ok()?);
        }
        if let Some(frames) = frames {
            let (frames, sub_frames) = match frames.split_once('.') {
                Some((frames, sub_frames)) => (digits(frames)?, digits(sub_frames)?),
                None => (digits(frames)?, 0.0),
            };
            time += (frames + sub_frames / self.sub_frames) / self.frames;
        }
        Some(time)
    }

    /// An offset: a number and its metric.
    fn offset(&self, expression: &str) -> Option<f64> {
        let split = expression
            .find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(expression.len());
        let (number, metric) = expression.split_at(split);
        if number.is_empty() || number.starts_with('.') || number.ends_with('.') {
            return None;
        }
        let number: f64 = number.parse().ok()?;
        Some(match metric {
            "h" => number * 3600.0,
            "m" => number * 60.0,
            "s" => number,
            "ms" => number / 1000.0,
            "f" => number / self.frames,
            "t" => number / self.ticks,
            _ => return None,
        })
    }
}

/// `part`, if it's digits alone.
fn digits(part: &str) -> Option<f64> {
    if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    part.parse().ok()
}

#[cfg(test)]
#[path = "tests/time.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/time_properties.rs"]
mod properties;
