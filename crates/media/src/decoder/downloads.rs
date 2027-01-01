//! Keeps the downloaded parts of an HLS stream that is opened many times, such
//! as for a cast.
//!
//! The first reader of a segment downloads it piece by piece. Other readers of
//! the same segment get the part that has arrived, and continue the download
//! from there.

use std::io::{self, Cursor, Read as _};
use std::sync::Arc;

use parking_lot::{Condvar, Mutex};

use super::segments::{Link, PIECE, WAIT_STEP, stopped};

/// The most bytes kept, those read last: of a 4K stream, about 40 s.
const MAX_BYTES: usize = 128 << 20;

/// What a download is known by: its address, and what it's opened with,
/// its bytes too.
type Key = (String, Vec<(String, String)>);

/// Connects to a download, from its start, given up once told to stop.
pub(super) type Connect = Box<dyn Fn(&dyn Fn() -> bool) -> io::Result<Box<dyn Link>> + Send>;

/// The downloaded parts of a stream, shared by everything that opens it.
///
/// At most 128 MiB are kept, plus the parts that something reads now. The
/// parts that were read last stay. A single part of more than half of this
/// size is not kept.
pub struct Downloads {
    kept: Mutex<Vec<Kept>>,
    /// The most bytes kept. One of more than half of it isn't.
    most: usize,
}

/// A download, and how many bytes of it came.
struct Kept {
    key: Key,
    download: Arc<Download>,
    bytes: usize,
}

impl Default for Downloads {
    fn default() -> Self {
        Self::of(MAX_BYTES)
    }
}

impl Downloads {
    /// Keeping `most` bytes.
    pub(super) fn of(most: usize) -> Self {
        Self {
            kept: Mutex::default(),
            most,
        }
    }

    /// What `url`, opened with `options`, has: from what was downloaded of
    /// it, and the rest over what `connect` connects to.
    pub(super) fn link(
        self: &Arc<Self>,
        url: &str,
        options: &[(String, String)],
        connect: Connect,
    ) -> Box<dyn Link> {
        let key = (url.to_owned(), options.to_vec());
        let mut kept = self.kept.lock();
        // The one read last goes last.
        let kept_before = (kept.iter().position(|kept| kept.key == key)).map(|at| kept.remove(at));
        let last = kept_before.unwrap_or_else(|| Kept {
            key,
            download: Arc::default(),
            bytes: 0,
        });
        let download = Arc::clone(&last.download);
        kept.push(last);
        drop(kept);
        Box::new(Reader {
            downloads: Arc::clone(self),
            download,
            connect,
            at: 0,
            alone: None,
        })
    }

    /// `more` bytes of `download` came: let go of others, those read
    /// longest ago first, while all come to more than the most. Those read
    /// now stay.
    fn grew(&self, download: &Arc<Download>, more: usize) {
        let mut kept = self.kept.lock();
        let grown = (kept.iter_mut()).find(|kept| Arc::ptr_eq(&kept.download, download));
        if let Some(grown) = grown {
            grown.bytes += more;
        }
        let mut bytes: usize = kept.iter().map(|kept| kept.bytes).sum();
        kept.retain(|kept| {
            // Held here alone: nothing reads it, nor can start to, as it'd
            // take it from here.
            let goes = bytes > self.most && Arc::strong_count(&kept.download) == 1;
            if goes {
                bytes -= kept.bytes;
            }
            !goes
        });
    }

    /// Let go of `download`, too long to keep.
    fn forget(&self, download: &Arc<Download>) {
        (self.kept.lock()).retain(|kept| !Arc::ptr_eq(&kept.download, download));
    }
}

#[cfg(test)]
impl Downloads {
    /// Whether nothing is kept.
    pub(super) fn is_empty(&self) -> bool {
        self.kept.lock().is_empty()
    }
}

/// Something downloaded, or coming.
#[derive(Default)]
struct Download {
    state: Mutex<State>,
    /// Rung as more came, or as it can be read on.
    changed: Condvar,
}

#[derive(Default)]
struct State {
    /// What came of it.
    body: Vec<u8>,
    rest: Rest,
}

/// The rest of a download.
#[derive(Default)]
enum Rest {
    /// Not connected to, or what connected to it broke off.
    #[default]
    Unconnected,
    /// Coming over this, once something reads on: whichever reader does, its
    /// reads give up as that one does.
    Open(Box<dyn Link>),
    /// A reader reads on now.
    Read,
    /// All came.
    None,
    /// It's too long to keep: each reads it over a connection of its own.
    TooLong,
}

/// What `connect` connects to, past its first `skipped` bytes, given up once
/// `stop` says so.
fn connected(
    connect: &Connect,
    skipped: usize,
    stop: &dyn Fn() -> bool,
) -> io::Result<Box<dyn Link>> {
    let mut link = connect(stop)?;
    let mut left = skipped;
    let mut piece = vec![0; PIECE.min(skipped)];
    while left > 0 {
        let most = left.min(piece.len());
        match link.read(&mut piece[..most], stop)? {
            0 => return Err(io::ErrorKind::UnexpectedEof.into()),
            read => left -= read,
        }
    }
    Ok(link)
}

/// What reads a download, from its start on.
struct Reader {
    downloads: Arc<Downloads>,
    download: Arc<Download>,
    connect: Connect,
    /// How much of it was read.
    at: usize,
    /// One too long to keep, read alone.
    alone: Option<Alone>,
}

/// A download that a reader reads alone: what came before, then the rest.
struct Alone {
    before: Cursor<Vec<u8>>,
    link: Box<dyn Link>,
}

impl Link for Reader {
    fn read(&mut self, buffer: &mut [u8], stop: &dyn Fn() -> bool) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        loop {
            if let Some(Alone { before, link }) = &mut self.alone {
                return match before.read(buffer)? {
                    0 => link.read(buffer, stop),
                    read => Ok(read),
                };
            }
            let mut state = self.download.state.lock();
            if let Some(came) = state.body.get(self.at..).filter(|came| !came.is_empty()) {
                let read = came.len().min(buffer.len());
                buffer[..read].copy_from_slice(&came[..read]);
                self.at += read;
                return Ok(read);
            }
            match std::mem::replace(&mut state.rest, Rest::Read) {
                Rest::None => {
                    state.rest = Rest::None;
                    return Ok(0);
                }
                Rest::TooLong => {
                    state.rest = Rest::TooLong;
                    drop(state);
                    self.alone = Some(Alone {
                        before: Cursor::default(),
                        link: connected(&self.connect, self.at, stop)?,
                    });
                }
                Rest::Read => {
                    if stop() {
                        return Err(stopped());
                    }
                    // What tells it to stop can't ring it.
                    self.download.changed.wait_for(&mut state, WAIT_STEP);
                }
                Rest::Unconnected => {
                    drop(state);
                    self.read_on(None, stop)?;
                }
                Rest::Open(link) => {
                    drop(state);
                    self.read_on(Some(link), stop)?;
                }
            }
        }
    }

    fn size(&self) -> Option<u64> {
        None
    }
}

impl Reader {
    /// Download more, over `link` or what it connects to where it's
    /// `None`: a piece, or all that's left where its server doesn't say how
    /// long it is. A connection left open that then breaks off couldn't be
    /// told from the end of one of those. It fails where nothing more came.
    fn read_on(&mut self, link: Option<Box<dyn Link>>, stop: &dyn Fn() -> bool) -> io::Result<()> {
        let more = self.more(link, stop);
        let mut state = self.download.state.lock();
        let (rest, failed) = match more {
            Ok(rest) => (rest, Ok(())),
            // What came is read first; past it, it's connected to again.
            Err(_) if state.body.len() > self.at => (Rest::Unconnected, Ok(())),
            Err(err) => (Rest::Unconnected, Err(err)),
        };
        state.rest = rest;
        self.download.changed.notify_all();
        failed
    }

    /// `read_on`, giving what's left after.
    fn more(&mut self, link: Option<Box<dyn Link>>, stop: &dyn Fn() -> bool) -> io::Result<Rest> {
        let mut link = match link {
            Some(link) => link,
            None => {
                let came = self.download.state.lock().body.len();
                connected(&self.connect, came, stop)?
            }
        };
        let size = link.size();
        let longest = self.downloads.most / 2;
        let too_long = |bytes: u64| usize::try_from(bytes).map_or(true, |bytes| bytes > longest);
        let mut piece = vec![0; PIECE];
        loop {
            if size.is_some_and(too_long) {
                return Ok(self.goes_alone(link));
            }
            let read = link.read(&mut piece, stop)?;
            if read == 0 {
                return Ok(Rest::None);
            }
            let came = {
                let mut state = self.download.state.lock();
                let whole = size.and_then(|size| usize::try_from(size).ok());
                if let Some(whole) = whole.filter(|_| state.body.capacity() == 0) {
                    state.body.reserve_exact(whole);
                }
                state.body.extend_from_slice(&piece[..read]);
                state.body.len()
            };
            self.download.changed.notify_all();
            self.downloads.grew(&self.download, read);
            if came > longest {
                return Ok(self.goes_alone(link));
            }
            if size.is_some() {
                return Ok(Rest::Open(link));
            }
        }
    }

    /// Read on over `link` alone, as it's too long to keep, from what came
    /// and wasn't read. Its other readers read it on their own, from where
    /// they are.
    fn goes_alone(&mut self, link: Box<dyn Link>) -> Rest {
        self.downloads.forget(&self.download);
        let mut before = Cursor::new(std::mem::take(&mut self.download.state.lock().body));
        before.set_position(self.at as u64);
        self.alone = Some(Alone { before, link });
        Rest::TooLong
    }
}

#[cfg(test)]
#[path = "tests/downloads_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/downloads.rs"]
mod tests;
