//! The menus of the controls: the audio track, the subtitles and the speed.

use media::decoder::MediaInfo;
use media::tempo::{SAME_SPEED, SPEEDS, speed_text};
use media::tracks::{Track, TrackKind};

/// A menu of the controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    Audio,
    Subtitles,
    Speed,
}

/// What an item of a menu changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    /// Plays the audio track with this index.
    Audio(usize),
    /// Shows the subtitle track with this index, or no subtitles.
    Subtitles(Option<usize>),
    /// Plays at this speed, where 1 is the normal speed.
    Speed(f64),
}

/// An item of a menu.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub title: String,
    pub pick: Pick,
    /// Whether this is the present choice.
    pub is_picked: bool,
}

impl Menu {
    /// All menus, in the order of their buttons.
    pub const ALL: [Self; 3] = [Self::Audio, Self::Subtitles, Self::Speed];

    /// Returns the name of the menu.
    pub fn name(self) -> &'static str {
        match self {
            Self::Audio => "Audio",
            Self::Subtitles => "Subtitles",
            Self::Speed => "Speed",
        }
    }

    /// Returns the symbols of the system for the button. The first one that
    /// this version of macOS has is the right one.
    pub fn symbols(self) -> &'static [&'static str] {
        match self {
            Self::Audio => &["waveform.circle"],
            Self::Subtitles => &["captions.bubble"],
            Self::Speed => &["gauge.with.dots.needle.67percent", "speedometer"],
        }
    }

    /// Returns `true` if the menu has something to choose from in a file.
    pub fn is_offered(self, info: &MediaInfo) -> bool {
        match self {
            Self::Audio => info.tracks(TrackKind::Audio).count() > 1,
            Self::Subtitles => info.tracks(TrackKind::Subtitle).next().is_some(),
            Self::Speed => true,
        }
    }

    /// Returns the items of the menu for a file that plays at `speed`.
    pub fn items(self, info: &MediaInfo, speed: f64) -> Vec<Item> {
        match self {
            Self::Audio => tracks(info, TrackKind::Audio, Pick::Audio),
            Self::Subtitles => {
                let off = Item {
                    title: "Off".into(),
                    pick: Pick::Subtitles(None),
                    is_picked: info.subtitle_track.is_none(),
                };
                let subtitles = tracks(info, TrackKind::Subtitle, |index| {
                    Pick::Subtitles(Some(index))
                });
                std::iter::once(off).chain(subtitles).collect()
            }
            Self::Speed => (SPEEDS.into_iter())
                .map(|each| Item {
                    title: speed_text(each),
                    pick: Pick::Speed(each),
                    is_picked: (each - speed).abs() < SAME_SPEED,
                })
                .collect(),
        }
    }
}

/// The tracks of `kind`. Tracks with the same name also have their format, to
/// tell them apart.
fn tracks(info: &MediaInfo, kind: TrackKind, pick: impl Fn(usize) -> Pick) -> Vec<Item> {
    let named: Vec<(&Track, String)> = (info.tracks(kind).enumerate())
        .map(|(at, track)| (track, track.label(at + 1)))
        .collect();
    let is_alone = |label: &str| named.iter().filter(|(_, other)| other == label).count() == 1;
    (named.iter())
        .map(|(track, label)| Item {
            title: if is_alone(label) {
                label.clone()
            } else {
                format!("{label} ({})", track.detail())
            },
            pick: pick(track.index),
            is_picked: info.selected(kind) == Some(track.index),
        })
        .collect()
}

#[cfg(test)]
#[path = "tests/menus.rs"]
mod tests;
