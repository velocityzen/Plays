//! The table of the casts that servers serve.
//!
//! The app holds the table, because more than one thread uses it. A server
//! adds and removes casts, and its listeners look up the cast of each request.
//! They look it up while the thread that owns the server waits for the device,
//! which gets the media before it answers.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use crate::job;
use crate::listening::Told;
use crate::server::{Beside, Cast, CastState, Subtitles, beside_names, name_stem};

/// The most MPEG-TS streams of a cast made at once. Each is encoded apart,
/// and a TV may ask over a few connections at once: past this, the oldest
/// still made is stopped, so they don't take every hardware encoder.
pub(crate) const MAX_STREAMS: usize = 2;

/// The casts that one or more servers serve now.
///
/// The app holds this value, behind a lock of its own. Each server gets a
/// function that reaches it, see [`Server::on`](crate::Server::on). If you
/// drop this value, all its casts stop.
#[derive(Default)]
pub struct Served {
    /// Each by its token.
    pub(crate) casts: HashMap<String, Serving>,
}

/// The current load of all servers of a [`Served`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Load {
    /// The number of casts.
    pub casts: usize,
    /// The number of open connections from devices.
    pub connections: usize,
    /// The number of jobs that make HLS segments now.
    pub jobs: usize,
}

impl Served {
    /// Returns the current load of the servers.
    pub fn load(&self) -> Load {
        // Casts of a server at one address have the same connections.
        let mut reached: Vec<&Arc<Told>> = Vec::new();
        for serving in self.casts.values() {
            let told = &serving.state.told;
            if !reached.iter().any(|other| Arc::ptr_eq(other, told)) {
                reached.push(told);
            }
        }
        Load {
            casts: self.casts.len(),
            connections: (reached.iter())
                .map(|told| told.connections().open().len())
                .sum(),
            jobs: (self.casts.values())
                .map(|serving| serving.state.jobs())
                .sum(),
        }
    }

    /// Returns all casts, in no particular order.
    pub fn casts(&self) -> Vec<Cast> {
        self.casts.values().map(Serving::cast).collect()
    }
}

/// A cast as it's served. Dropped, it's closed: what's made or read for it
/// stops.
pub(crate) struct Serving {
    pub(crate) state: Arc<CastState>,
    /// Each MPEG-TS stream made, oldest first, to stop.
    pub(crate) streams: Vec<Arc<job::Stream>>,
    pub(crate) subtitles: Option<Arc<Subtitles>>,
    /// Files and pictures beside the media served as they are, by the
    /// names they're served by (`Server::add_beside`, `add_picture`).
    beside: Vec<(String, Beside)>,
}

impl Serving {
    pub(crate) fn new(state: Arc<CastState>, subtitles: Option<Arc<Subtitles>>) -> Self {
        Self {
            state,
            streams: Vec::new(),
            subtitles,
            beside: Vec::new(),
        }
    }

    pub(crate) fn cast(&self) -> Cast {
        Cast {
            state: Arc::clone(&self.state),
            has_subtitles: self.subtitles.is_some(),
        }
    }

    /// Whether the device gets anything from the server: all but media it
    /// fetches itself, and subtitles or other files beside that.
    pub(crate) fn served(&self) -> bool {
        !self.state.is_direct() || self.subtitles.is_some() || !self.beside.is_empty()
    }

    /// `subtitles` take the place of those it has, which are read no more.
    pub(crate) fn set_subtitles(&mut self, subtitles: Option<Arc<Subtitles>>) {
        if let Some(replaced) = std::mem::replace(&mut self.subtitles, subtitles) {
            replaced.stop();
        }
    }

    /// Serve `asked` beside the media, `sub` with it, if it has one: the name
    /// it's served by, the same where it's served already.
    pub(crate) fn add_beside(&mut self, asked: Beside, sub: Option<PathBuf>) -> String {
        if let Some((name, _)) = self.beside.iter().find(|(_, served)| *served == asked) {
            return name.clone();
        }
        let mut stems: Vec<&str> = (self.beside.iter())
            .map(|(name, _)| name_stem(name))
            .collect();
        stems.dedup();
        let named = beside_names(asked, sub, stems.len());
        let name = named[0].0.clone();
        self.beside.extend(named);
        name
    }

    /// Serve the file named `name` no more, nor what's served with it.
    pub(crate) fn remove_beside(&mut self, name: &str) {
        self.beside
            .retain(|(served, _)| name_stem(served) != name_stem(name));
    }

    /// The file or picture served beside the media as `name`.
    pub(crate) fn beside(&self, name: &str) -> Option<&Beside> {
        (self.beside.iter())
            .find(|(served, _)| served == name)
            .map(|(_, beside)| beside)
    }

    /// A stream about to be made, stopped by the cast closing, or by
    /// `MAX_STREAMS` newer ones. One that's ended, or that nothing holds,
    /// is let go of.
    pub(crate) fn new_stream(&mut self) -> Arc<job::Stream> {
        let stream = Arc::new(job::Stream::default());
        self.streams
            .retain(|stream| Arc::strong_count(stream) > 1 && !stream.made());
        if self.streams.len() >= MAX_STREAMS {
            self.streams.remove(0).stop();
        }
        self.streams.push(Arc::clone(&stream));
        stream
    }
}

impl Drop for Serving {
    fn drop(&mut self) {
        self.state.stop.store(true, Ordering::Relaxed);
        for stream in &self.streams {
            stream.stop();
        }
        self.set_subtitles(None);
        self.state.close();
    }
}

/// Has the app run a function on its table.
type Reach = dyn Fn(&mut dyn FnMut(&mut Served)) + Send + Sync;

/// The app's table, as a server and its listeners reach it.
#[derive(Clone)]
pub(crate) struct Table(Arc<Reach>);

impl Table {
    pub(crate) fn new(reach: impl Fn(&mut dyn FnMut(&mut Served)) + Send + Sync + 'static) -> Self {
        Self(Arc::new(reach))
    }

    /// What `work` makes of the table; none where the app has none anymore,
    /// and doesn't run it.
    pub(crate) fn with<T>(&self, work: impl FnOnce(&mut Served) -> T) -> Option<T> {
        let (mut work, mut made) = (Some(work), None);
        (self.0)(&mut |served| {
            if let Some(work) = work.take() {
                made = Some(work(served));
            }
        });
        made
    }

    /// What `work` makes of the cast of `token`, if it's served.
    pub(crate) fn of<T>(&self, token: &str, work: impl FnOnce(&mut Serving) -> T) -> Option<T> {
        self.with(|served| served.casts.get_mut(token).map(work))
            .flatten()
    }

    /// A stream about to be made for the cast of `token`: stopped, where
    /// that's over.
    pub(crate) fn new_stream(&self, token: &str) -> Arc<job::Stream> {
        self.of(token, Serving::new_stream).unwrap_or_else(|| {
            let stream = Arc::new(job::Stream::default());
            stream.stop();
            stream
        })
    }
}

#[cfg(test)]
#[path = "tests/served.rs"]
mod tests;
