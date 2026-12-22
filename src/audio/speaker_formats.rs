//! The format each AirPlay speaker played in, buffered or in realtime,
//! kept in the app's folder (`airplay-sound.json`) by the speaker's id, so
//! the next connection to it starts there rather than from the best it
//! lists: what played ten seconds without an error, or one down from what
//! was lost before then. Without a folder, as in tests, they're kept while
//! the app runs.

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

pub struct SpeakerFormats {
    file: Option<PathBuf>,
    /// Each speaker's sound, by its id, as `Sound::name` gives it.
    kept: Mutex<BTreeMap<String, String>>,
}

impl SpeakerFormats {
    /// Those kept in `folder`: none if there's no file, or it can't be
    /// read, in which case it's saved over once there's one to keep.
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

    /// Where to start speaker `id` from, if one's kept that Plays still
    /// sends.
    pub fn start_for(&self, id: &str) -> Option<Sound> {
        self.kept.lock().get(id).and_then(|name| Sound::named(name))
    }

    /// Speaker `id` played ten seconds in `sound`: it starts there next.
    pub fn played(&self, id: &str, sound: Sound) {
        self.keep(id, Some(sound));
    }

    /// Speaker `id` was lost in `sound` before it played ten seconds: it
    /// starts one down next, from buffered to realtime, from realtime to
    /// the next format; lost in the last, from its best again.
    pub fn lost(&self, id: &str, sound: Sound) {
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
        self.save(&kept);
    }

    fn save(&self, kept: &BTreeMap<String, String>) {
        let Some(path) = &self.file else {
            return;
        };
        let result = serde_json::to_string_pretty(kept)
            .map_err(std::io::Error::from)
            .and_then(|json| files::write_whole(path, json.as_bytes()));
        if let Err(err) = result {
            log::warn!("could not save {}: {err}", path.display());
        }
    }
}

/// What speaker `id`, playing in `sound`, does, kept in `formats` as it
/// happens: settled, it played there; lost before it settled, it didn't.
/// Then `on_event` hears it, but for its settling, which is kept alone.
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
            formats.played(&id, sound);
        }
        DeviceEvent::Lost => {
            if !settled.load(Ordering::Relaxed) {
                log::info!("airplay: {id} was lost before it settled in {sound}");
                formats.lost(&id, sound);
            }
            on_event(event);
        }
        DeviceEvent::Followed | DeviceEvent::Asked(_) | DeviceEvent::Volume(_) => on_event(event),
    }
}

#[cfg(test)]
#[path = "tests/speaker_formats.rs"]
mod tests;
