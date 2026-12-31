//! Seeks in a source by its keyframes.
//!
//! A copy or a decoder can start only at a keyframe. FFmpeg does not always
//! seek to one, so [`keyframe_by`] seeks again until it has one before the
//! time.

use ffmpeg::ffi;
use ffmpeg::format::context::Input;
use ffmpeg_next as ffmpeg;

use crate::Error;

/// How far past its target a keyframe may be and still be taken as at it, in
/// seconds.
pub(crate) const EPSILON: f64 = 1e-3;
/// How far before its target a seek goes again, at first, where the
/// picture's keyframe after where it landed is past the target, in
/// seconds: twice as far each time after.
pub(crate) const SEEK_BACK: f64 = 1.0;
/// The most times a seek goes further back: some 4 minutes back in all.
pub(crate) const MAX_SEEKS_BACK: u32 = 8;
/// Packets read after a seek to find the picture's first keyframe, at most.
pub(crate) const PEEK_PACKETS: usize = 512;

/// Seek `input` by `stream`, or the one FFmpeg picks for -1, to where it
/// has a keyframe at or before `ts`, in its time base, or `AV_TIME_BASE`
/// units.
pub(crate) fn seek_to(input: &mut Input, stream: i32, ts: i64) -> Result<(), Error> {
    // SAFETY: the context is open; seeking to the keyframe at or before
    // `ts`.
    let result =
        unsafe { ffi::avformat_seek_file(input.as_mut_ptr(), stream, i64::MIN, ts, ts, 0) };
    if result < 0 {
        return Err(Error::Source(format!(
            "can't seek in the media: {}",
            ffmpeg::Error::from(result)
        )));
    }
    Ok(())
}

/// Seek `input` to where its `video` stream has a keyframe at or before
/// `ts`, in `AV_TIME_BASE` units, to decode or copy the picture from.
/// FFmpeg seeks some files, as MPEG-TS, by their packets' times alone,
/// landing on one before the target that needn't be a keyframe; the first
/// after it can be past the target, or, near the end, there's none. Then
/// it seeks further back, by `SEEK_BACK` and twice as far each time
/// after, until the keyframe read isn't past the target, and then where
/// that seek went, again; or, landing where it did before, at the start,
/// there, as the first keyframe of all is the next one. Else where it first
/// went.
pub(crate) fn keyframe_by(input: &mut Input, ts: i64, video: usize) -> Result<(), Error> {
    let time_base = input
        .stream(video)
        .map(|stream| f64::from(stream.time_base()))
        .unwrap_or_default();
    let target = ts as f64 / f64::from(ffi::AV_TIME_BASE);
    let mut back = 0.0;
    let mut landed = None;
    for _ in 0..=MAX_SEEKS_BACK {
        let earlier = ts.saturating_sub((back * f64::from(ffi::AV_TIME_BASE)) as i64);
        seek_to(input, -1, earlier)?;
        let (first, read) = first_keyframe(input, video);
        match read {
            Read::Key { pts } if pts as f64 * time_base <= target + EPSILON => {
                // Where it landed again, as each format seeks by times of
                // its own: MPEG-TS by decoding times, MP4 by others.
                return seek_to(input, -1, earlier);
            }
            Read::Key { .. } if first == landed => return seek_to(input, -1, earlier),
            Read::Unknown => break,
            Read::Key { .. } | Read::End => {}
        }
        if first == landed {
            break;
        }
        landed = first;
        back = if back == 0.0 { SEEK_BACK } else { back * 2.0 };
    }
    seek_to(input, -1, ts)
}

/// A packet read: its stream and its decoding and presentation times.
type Seen = (usize, Option<i64>, Option<i64>);

/// What reading for the picture's first keyframe found.
enum Read {
    /// It, when it shows, in its stream's time base.
    Key { pts: i64 },
    /// The picture's packets, but none before the end.
    End,
    /// Nothing of the picture, or none of its first `PEEK_PACKETS` packets
    /// a keyframe.
    Unknown,
}

/// Read `input` to the first keyframe of its `video` stream: the first
/// packet read, its stream and times, and what was found.
fn first_keyframe(input: &mut Input, video: usize) -> (Option<Seen>, Read) {
    let mut first = None;
    let (mut read, mut pictured) = (0, false);
    for (stream, packet) in input.packets().take(PEEK_PACKETS) {
        read += 1;
        first = first.or(Some((stream.index(), packet.dts(), packet.pts())));
        if stream.index() != video {
            continue;
        }
        pictured = true;
        if packet.is_key()
            && let Some(pts) = packet.pts().or(packet.dts())
        {
            return (first, Read::Key { pts });
        }
    }
    // Fewer read than it would, it's read to the end.
    let ended = read < PEEK_PACKETS;
    (
        first,
        if pictured && ended {
            Read::End
        } else {
            Read::Unknown
        },
    )
}
