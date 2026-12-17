//! What a test sees of a player's video decoder, and the frames it gives
//! it to make pictures of apart.

use decoders::decoding::Seen;

use super::converting::Job;
use super::converting::hooks::Watch;
use super::{Session, VideoDecoder};

impl VideoDecoder {
    /// Whether it decodes on the GPU.
    pub(in crate::media::decoder) fn on_hardware(&self) -> bool {
        self.decoder.hardware().is_some()
    }

    /// What a test sees of the thread its pictures are made on apart, from
    /// another thread, once there's one.
    pub(in crate::media::decoder) fn converting_watch(&self) -> Option<Watch> {
        match &self.apart {
            Some(Ok(converting)) => Some(converting.watch()),
            _ => None,
        }
    }

    /// What a test sees of its second decoder from another thread, once
    /// there's one.
    pub(in crate::media::decoder) fn twin_watch(&self) -> Option<Seen> {
        match &self.twin {
            Some(Ok(twin)) => Some(twin.seen()),
            _ => None,
        }
    }

    /// Give a grey frame at `pts` to be made apart, as one decoded on the
    /// GPU is (`apart`), the frame out of it last.
    pub(in crate::media::decoder) fn make_apart(&mut self, pts: f64, session: &Session) {
        self.position = Some(pts);
        let converting = self.apart(session).expect("converting apart");
        assert!(converting.convert(Job::grey(pts, session.serial)));
    }
}
