use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;

use super::*;
use crate::testing::Gate;

/// How much a read of the network gives at most.
const CHUNK: usize = 1000;

/// Bytes that tell where in what they are: each its place, wrapped.
fn bytes(seed: usize, size: usize) -> Vec<u8> {
    (0..size).map(|at| ((at + seed * 7) % 251) as u8).collect()
}

/// Something on a network, and how it comes.
#[derive(Clone)]
pub(super) struct Remote {
    pub(super) body: Vec<u8>,
    /// Whether its server says how long it is.
    pub(super) sized: bool,
    /// How much of it comes over the next connection before that breaks
    /// off, if it does.
    breaks: Arc<Mutex<Option<usize>>>,
    /// How many times it was connected to.
    connected: Arc<AtomicUsize>,
    /// How many bytes came, over all of them.
    came: Arc<AtomicUsize>,
}

impl Remote {
    pub(super) fn new(seed: usize, size: usize) -> Self {
        Self {
            body: bytes(seed, size),
            sized: true,
            breaks: Arc::default(),
            connected: Arc::default(),
            came: Arc::default(),
        }
    }

    fn unsized_of(seed: usize, size: usize) -> Self {
        Self {
            sized: false,
            ..Self::new(seed, size)
        }
    }

    /// Break off the next connection to it after `bytes` more.
    pub(super) fn break_after(&self, bytes: usize) {
        *self.breaks.lock() = Some(bytes);
    }

    fn connect(&self) -> Connect {
        let remote = self.clone();
        Box::new(move |stop| {
            remote.connected.fetch_add(1, Ordering::Relaxed);
            if stop() {
                return Err(stopped());
            }
            Ok(Box::new(Coming {
                breaks: remote.breaks.lock().take(),
                remote: remote.clone(),
                at: 0,
            }))
        })
    }

    /// How many times it was connected to, and how many bytes came.
    fn came(&self) -> (usize, usize) {
        (
            self.connected.load(Ordering::Relaxed),
            self.came.load(Ordering::Relaxed),
        )
    }
}

/// A connection to a `Remote`.
struct Coming {
    remote: Remote,
    at: usize,
    breaks: Option<usize>,
}

impl Link for Coming {
    fn read(&mut self, buffer: &mut [u8], stop: &dyn Fn() -> bool) -> io::Result<usize> {
        if stop() {
            return Err(stopped());
        }
        let mut most = buffer.len().min(CHUNK);
        if let Some(breaks) = &mut self.breaks {
            if *breaks == 0 {
                return Err(io::ErrorKind::ConnectionReset.into());
            }
            most = most.min(*breaks);
        }
        let rest = &self.remote.body[self.at..];
        let read = most.min(rest.len());
        buffer[..read].copy_from_slice(&rest[..read]);
        self.at += read;
        if let Some(breaks) = &mut self.breaks {
            *breaks -= read;
        }
        self.remote.came.fetch_add(read, Ordering::Relaxed);
        Ok(read)
    }

    fn size(&self) -> Option<u64> {
        let left = self.remote.body.len() - self.at;
        self.remote.sized.then_some(left as u64)
    }
}

/// Not stopped.
pub(super) fn on() -> bool {
    false
}

/// `remote`, at `url`, read through `downloads`.
pub(super) fn open(downloads: &Arc<Downloads>, url: &str, remote: &Remote) -> Box<dyn Link> {
    downloads.link(url, &[], remote.connect())
}

/// The next `most` bytes of `link`, or fewer where it ends first.
fn some(link: &mut dyn Link, most: usize) -> io::Result<Vec<u8>> {
    some_till(link, most, &on)
}

/// As `some`, given up once `stop` says so.
fn some_till(link: &mut dyn Link, most: usize, stop: &dyn Fn() -> bool) -> io::Result<Vec<u8>> {
    let mut read = vec![0; most];
    let mut at = 0;
    while at < most {
        match link.read(&mut read[at..], stop)? {
            0 => break,
            more => at += more,
        }
    }
    read.truncate(at);
    Ok(read)
}

/// All that's left of `link`.
fn rest(link: &mut dyn Link) -> io::Result<Vec<u8>> {
    some(link, 1 << 20)
}

#[test]
fn what_was_read_once_is_not_downloaded_again() {
    for remote in [Remote::new(1, 5500), Remote::unsized_of(1, 5500)] {
        let downloads = Arc::new(Downloads::default());
        for _ in 0..3 {
            let read = rest(&mut *open(&downloads, "a", &remote)).unwrap();
            assert!(read == remote.body, "sized: {}", remote.sized);
        }
        assert_eq!(remote.came(), (1, 5500), "sized: {}", remote.sized);
    }
}

/// Nothing is connected to till it's read, nor for a read of nothing; an
/// empty one is empty, once.
#[test]
fn nothing_is_downloaded_till_its_read() {
    let (downloads, remote) = (Arc::new(Downloads::default()), Remote::new(1, 10));
    let mut link = open(&downloads, "a", &remote);
    assert_eq!(link.read(&mut [], &on).unwrap(), 0);
    assert_eq!(remote.came(), (0, 0));
    assert_eq!(rest(&mut *link).unwrap(), remote.body);
    for empty in [Remote::new(1, 0), Remote::unsized_of(1, 0)] {
        let downloads = Arc::new(Downloads::default());
        for _ in 0..2 {
            assert!(
                rest(&mut *open(&downloads, "b", &empty))
                    .unwrap()
                    .is_empty()
            );
        }
        assert_eq!(empty.came(), (1, 0));
    }
}

/// The same address opened with other options, as for another range of its
/// bytes, is another download.
#[test]
fn each_range_of_a_file_is_kept_apart() {
    let downloads = Arc::new(Downloads::default());
    let ranges = [Remote::new(1, 3000), Remote::new(2, 2000)];
    for _ in 0..2 {
        for (offset, remote) in ["0", "3000"].into_iter().zip(&ranges) {
            let options = [("offset".to_owned(), offset.to_owned())];
            let mut link = downloads.link("a", &options, remote.connect());
            assert!(rest(&mut *link).unwrap() == remote.body, "from {offset}");
        }
    }
    assert_eq!(ranges.map(|range| range.came().0), [1, 1]);
}

/// Two that read the same take turns to download it, over one connection:
/// whichever is ahead does, wherever the other left it, and one let go of
/// halfway leaves its connection to the next.
#[test]
fn those_reading_the_same_share_one_connection() {
    let (downloads, remote) = (Arc::new(Downloads::default()), Remote::new(1, 200_000));
    let mut first = open(&downloads, "a", &remote);
    let mut second = open(&downloads, "a", &remote);
    let mut read = [Vec::new(), Vec::new()];
    for turn in 1..=10 {
        read[0].extend(some(&mut *first, 3000 * turn).unwrap());
        read[1].extend(some(&mut *second, 4000 * turn).unwrap());
    }
    drop(first);
    read[1].extend(rest(&mut *second).unwrap());
    assert!(remote.body.starts_with(&read[0]));
    assert!(read[1] == remote.body);
    assert_eq!(remote.came(), (1, 200_000));
}

/// One broken off halfway fails for what read it, once it has what came,
/// and is connected to again if it, or the next, reads on: what came is
/// kept, and none is given twice or left out.
#[test]
fn one_broken_off_is_read_on_from_where_it_broke() {
    for remote in [Remote::new(1, 9000), Remote::unsized_of(1, 9000)] {
        let sized = remote.sized;
        let downloads = Arc::new(Downloads::default());
        let mut link = open(&downloads, "a", &remote);
        remote.break_after(2500);
        let first = some(&mut *link, 2500).unwrap();
        assert!(first == remote.body[..2500], "sized: {sized}");
        let broken = some(&mut *link, 1).map_err(|err| err.kind());
        // An unsized one is read to its end at once, so it broke then.
        if sized {
            assert_eq!(broken, Err(io::ErrorKind::ConnectionReset));
            assert!(rest(&mut *link).unwrap() == remote.body[2500..]);
        } else {
            assert_eq!(broken.unwrap(), remote.body[2500..2501]);
        }
        let again = rest(&mut *open(&downloads, "a", &remote)).unwrap();
        assert!(again == remote.body, "sized: {sized}");
        // What came before is passed over, over the second connection.
        assert_eq!(remote.came(), (2, 9000 + 2500), "sized: {sized}");
    }
}

/// One that breaks off again where it did before, or ends there, fails: it's
/// not taken for all of it.
#[test]
fn one_that_ends_before_where_it_broke_fails() {
    let downloads = Arc::new(Downloads::default());
    let remote = Remote::new(1, 9000);
    let mut link = open(&downloads, "a", &remote);
    remote.break_after(5000);
    assert!(rest(&mut *link).is_err());
    remote.break_after(4000);
    assert!(rest(&mut *link).is_err(), "it breaks off again");
    let shorter = Remote::new(1, 4000);
    let mut link = open(&downloads, "a", &shorter);
    let read = some(&mut *link, 5000).unwrap();
    assert!(read == remote.body[..5000], "what came before");
    let err = link.read(&mut [0], &on).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
}

/// What can't be connected to fails for each that reads it, asked again.
#[test]
fn one_that_cannot_be_connected_to_fails_each_time() {
    let downloads = Arc::new(Downloads::default());
    let asked = Arc::new(AtomicUsize::new(0));
    for time in 1..=2 {
        let counted = Arc::clone(&asked);
        let refused: Connect = Box::new(move |_| {
            counted.fetch_add(1, Ordering::Relaxed);
            Err(io::ErrorKind::NotFound.into())
        });
        let mut link = downloads.link("a", &[], refused);
        let err = link.read(&mut [0], &on).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
        assert_eq!(asked.load(Ordering::Relaxed), time);
    }
    let remote = Remote::new(1, 3000);
    let read = rest(&mut *open(&downloads, "a", &remote)).unwrap();
    assert!(read == remote.body, "once it can be");
}

/// Over a connection another left, a read gives up as its own reader is
/// told to stop, not as the one that connected is.
#[test]
fn a_read_gives_up_as_its_own_reader_is_told_to() {
    let (downloads, remote) = (Arc::new(Downloads::default()), Remote::new(1, 200_000));
    let mut first = open(&downloads, "a", &remote);
    let mut second = open(&downloads, "a", &remote);
    let told = AtomicBool::new(false);
    some_till(&mut *first, 10, &|| told.load(Ordering::Relaxed)).unwrap();
    told.store(true, Ordering::Relaxed);
    let read = some(&mut *second, 150_000).unwrap();
    assert!(read == remote.body[..150_000], "the first told to stop");
    assert_eq!(remote.came().0, 1);
    let more = some_till(&mut *second, 50_000, &|| true);
    assert!(more.is_err(), "told to stop");
    assert!(rest(&mut *first).unwrap() == remote.body[10..]);
}

/// One too long to keep, read by each alone, gives up as its reader is told
/// to, as it reads on over the connection it has.
#[test]
fn one_read_alone_gives_up_as_its_reader_is_told_to() {
    let (downloads, long) = (Arc::new(Downloads::of(10_000)), Remote::new(1, 6000));
    let mut link = open(&downloads, "long", &long);
    some(&mut *link, 700).unwrap();
    assert!(some_till(&mut *link, 5000, &|| true).is_err());
    assert_eq!(long.came().0, 1, "over the one it has");
}

/// Told to stop as it connects, a read fails, and the next one that isn't
/// connects again and misses none.
#[test]
fn a_read_told_to_stop_as_it_connects_leaves_the_rest_to_the_next() {
    let (downloads, remote) = (Arc::new(Downloads::default()), Remote::new(1, 9000));
    let mut link = open(&downloads, "a", &remote);
    assert!(some_till(&mut *link, 1, &|| true).is_err());
    assert_eq!(remote.came(), (1, 0), "nothing came");
    assert!(rest(&mut *link).unwrap() == remote.body);
    assert_eq!(remote.came(), (2, 9000));
}

/// A download held at its first read till its gate opens, reading nothing.
struct Held(Arc<Gate>, Vec<u8>);

impl Link for Held {
    fn read(&mut self, buffer: &mut [u8], _: &dyn Fn() -> bool) -> io::Result<usize> {
        self.0.pass();
        let read = buffer.len().min(self.1.len());
        buffer[..read].copy_from_slice(&self.1[..read]);
        self.1.drain(..read);
        Ok(read)
    }

    fn size(&self) -> Option<u64> {
        Some(self.1.len() as u64)
    }
}

/// While one downloads, another that reads the same waits for it, given
/// what comes, or gives up once told to.
#[test]
fn one_reading_what_another_downloads_waits_for_it_or_gives_up() {
    let downloads = Arc::new(Downloads::default());
    let (gate, body) = (Arc::new(Gate::default()), bytes(1, 5000));
    let connect = || -> Connect {
        let (gate, body) = (Arc::clone(&gate), body.clone());
        Box::new(move |_| Ok(Box::new(Held(Arc::clone(&gate), body.clone()))))
    };
    let never: fn() -> Connect = || Box::new(|_| panic!("it's coming"));
    thread::scope(|scope| {
        let mut first = downloads.link("a", &[], connect());
        let first = scope.spawn(move || rest(&mut *first));
        gate.wait_reached(1);
        // Told to stop as it waits: at the second look.
        let looked = AtomicUsize::new(0);
        let stop = || looked.fetch_add(1, Ordering::Relaxed) > 0;
        let mut told = downloads.link("a", &[], never());
        assert!(told.read(&mut [0], &stop).is_err());
        let (waits, waited) = std::sync::mpsc::channel();
        let looks = move || {
            waits.send(()).ok();
            false
        };
        let mut second = downloads.link("a", &[], never());
        let second = scope.spawn(move || some_till(&mut *second, 1 << 20, &looks));
        waited.recv().unwrap();
        gate.open();
        assert!(first.join().unwrap().unwrap() == body);
        assert!(second.join().unwrap().unwrap() == body);
    });
}

/// Past the most bytes kept, those read longest ago go: one read again
/// since stays, and so does one being read.
#[test]
fn those_read_longest_ago_go_first() {
    let downloads = Arc::new(Downloads::of(9_500));
    let remotes: Vec<_> = (0..5).map(|seed| Remote::new(seed, 3000)).collect();
    let read = |number: usize| {
        let read = rest(&mut *open(
            &downloads,
            &number.to_string(),
            &remotes[number],
        ));
        assert!(read.unwrap() == remotes[number].body, "{number}");
    };
    let connected = || -> Vec<usize> { remotes.iter().map(|remote| remote.came().0).collect() };
    let mut held = open(&downloads, "0", &remotes[0]);
    some(&mut *held, 10).unwrap();
    for number in [1, 2, 1] {
        read(number);
    }
    assert_eq!(connected(), [1, 1, 1, 0, 0]);
    // Four are more than it keeps: the third goes, read before the second.
    read(3);
    read(1);
    assert_eq!(connected(), [1, 1, 1, 1, 0]);
    read(2);
    assert_eq!(connected(), [1, 1, 2, 1, 0]);
    // The first, read all along, is still there.
    assert!(rest(&mut *held).unwrap() == remotes[0].body[10..]);
    drop(held);
    read(0);
    assert_eq!(connected()[0], 1);
    let kept: usize = downloads.kept.lock().iter().map(|kept| kept.bytes).sum();
    assert!(kept <= 9_500, "{kept} bytes kept");
}

/// One longer than half of what's kept is read by each on its own, over a
/// connection of its own, from where it was: it pushes nothing out.
#[test]
fn one_too_long_to_keep_is_read_by_each_alone() {
    for long in [Remote::new(1, 6000), Remote::unsized_of(1, 6000)] {
        let sized = long.sized;
        let downloads = Arc::new(Downloads::of(10_000));
        let short = Remote::new(2, 4000);
        assert!(rest(&mut *open(&downloads, "short", &short)).is_ok());
        let mut first = open(&downloads, "long", &long);
        let mut second = open(&downloads, "long", &long);
        let begun = some(&mut *first, 700).unwrap();
        // No room is made for all of it, where its server says how long it is.
        let kept = downloads.kept.lock().len();
        assert_eq!(kept, 1, "the short one alone, sized: {sized}");
        let theirs = some(&mut *second, 900).unwrap();
        assert!(begun == long.body[..700] && theirs == long.body[..900]);
        assert!(rest(&mut *first).unwrap() == long.body[700..], "{sized}");
        assert!(rest(&mut *second).unwrap() == long.body[900..], "{sized}");
        assert_eq!(long.came().0, 2, "sized: {sized}");
        assert!(rest(&mut *open(&downloads, "short", &short)).is_ok());
        assert_eq!(short.came().0, 1, "still kept");
        assert!(rest(&mut *open(&downloads, "long", &long)).unwrap() == long.body);
        assert_eq!(long.came().0, 3);
    }
    // Half of it, no more, is kept.
    let (downloads, half) = (Arc::new(Downloads::of(10_000)), Remote::new(1, 5000));
    for _ in 0..2 {
        assert!(rest(&mut *open(&downloads, "half", &half)).unwrap() == half.body);
    }
    assert_eq!(half.came().0, 1);
}
