//! The audio format that worked on each AirPlay speaker.
//!
//! A speaker lists the formats that it accepts, but not each of them plays
//! without errors. This module remembers the format to start with at the next
//! connection, buffered or in realtime. A format works if the speaker played
//! it for ten seconds without an error. If the connection breaks earlier, the
//! next connection starts one format lower.
//!
//! The formats are in the file `airplay-sound.json` in the folder of the app,
//! under the id of the speaker. Without a folder, as in tests, they are kept
//! only while the app runs.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use airplay::Sound;
use media::output::DeviceEvent;
use parking_lot::Mutex;

use crate::files::{self, Folder};

const FILE: &str = "airplay-sound.json";

/// The formats to start each speaker with, saved to a file on each change.
pub struct SpeakerFormats {
    file: Option<PathBuf>,
    /// Each speaker's sound, by its id, as `Sound::name` gives it.
    kept: Mutex<BTreeMap<String, String>>,
}

impl SpeakerFormats {
    /// Reads the formats that are saved in `folder`.
    ///
    /// The result is empty if there is no file, or if the file cannot be read.
    /// The next change then replaces an unreadable file.
    pub fn load(folder: &Folder) -> Self {
        let file = folder.file(FILE);
        let kept = file
            .as_ref()
            .and_then(|path| {
                let text = fs::read_to_string(path).ok()?;
                serde_json::from_str(&text)
                    .inspect_err(|err| log::warn!("ignoring {}: {err}", path.display()))
                    .ok()
            })
            .unwrap_or_default();
        Self {
            file,
            kept: Mutex::new(kept),
        }
    }

    /// Returns the format to start speaker `id` with.
    ///
    /// Returns `None` if no format is saved, or if Plays does not send the
    /// saved format anymore.
    pub fn start_for(&self, id: &str) -> Option<Sound> {
        self.kept
            .lock()
            .get(id)
            .and_then(|name| Sound::from_name(name))
    }

    /// Records that speaker `id` played `sound` for ten seconds. The next
    /// connection starts with the same format.
    pub fn record_success(&self, id: &str, sound: Sound) {
        self.keep(id, Some(sound));
    }

    /// Records that the connection to speaker `id` broke before it played
    /// `sound` for ten seconds.
    ///
    /// The next connection starts one step lower: from buffered to realtime,
    /// or from realtime to the next format. After the last step, it starts
    /// again with the best format of the speaker.
    pub fn record_loss(&self, id: &str, sound: Sound) {
        self.keep(id, sound.below());
    }

    fn keep(&self, id: &str, sound: Option<Sound>) {
        let mut kept = self.kept.lock();
        let name = sound.map(Sound::name);
        if kept.get(id) == name.as_ref() {
            return;
        }
        match name {
            Some(name) => kept.insert(id.to_owned(), name),
            None => kept.remove(id),
        };
        files::save_json(self.file.as_deref(), &*kept, None);
    }
}

/// Wraps `on_event` so that the events of speaker `id` also update `formats`.
///
/// `sound` is the format that the speaker plays in. The wrapper records
/// whether that format worked. It passes on every event except
/// [`DeviceEvent::Settled`], which only matters here.
pub fn keeping(
    formats: Arc<SpeakerFormats>,
    id: String,
    sound: Sound,
    on_event: impl Fn(DeviceEvent) + Send + 'static,
) -> impl Fn(DeviceEvent) + Send + 'static {
    let settled = AtomicBool::new(false);
    move |event| match event {
        DeviceEvent::Settled => {
            settled.store(true, Ordering::Relaxed);
            formats.record_success(&id, sound);
        }
        DeviceEvent::Lost => {
            if !settled.load(Ordering::Relaxed) {
                log::info!("airplay: {id} was lost before it settled in {sound}");
                formats.record_loss(&id, sound);
            }
            on_event(event);
        }
        DeviceEvent::Followed | DeviceEvent::Asked(_) | DeviceEvent::Volume(_) => on_event(event),
    }
}

#[cfg(test)]
#[path = "tests/speaker_formats.rs"]
mod tests;
