//! The kinds of ProRes. A GPU can support some kinds and not others.

use ffmpeg::codec;
use ffmpeg_next as ffmpeg;

/// A kind of ProRes.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum ProRes {
    /// ProRes 422 Proxy.
    Proxy,
    /// ProRes 422 LT.
    Lt,
    /// ProRes 422.
    Standard,
    /// ProRes 422 HQ.
    Hq,
    /// ProRes 4444.
    P4444,
    /// ProRes 4444 XQ.
    Xq,
    /// ProRes RAW and ProRes RAW HQ.
    Raw,
}

impl ProRes {
    /// All kinds.
    pub const ALL: [Self; 7] = [
        Self::Proxy,
        Self::Lt,
        Self::Standard,
        Self::Hq,
        Self::P4444,
        Self::Xq,
        Self::Raw,
    ];

    /// Returns the four-character code that files and VideoToolbox use for
    /// this kind.
    ///
    /// For [`Raw`](Self::Raw), this is the code of ProRes RAW, and not the one
    /// of ProRes RAW HQ (`aprh`).
    pub const fn fourcc(self) -> [u8; 4] {
        *match self {
            Self::Proxy => b"apco",
            Self::Lt => b"apcs",
            Self::Standard => b"apcn",
            Self::Hq => b"apch",
            Self::P4444 => b"ap4h",
            Self::Xq => b"ap4x",
            Self::Raw => b"aprn",
        }
    }

    /// Returns the kind with the four-character code `fourcc`, or `None` if
    /// there is none.
    pub fn of_fourcc(fourcc: [u8; 4]) -> Option<Self> {
        match &fourcc {
            b"aprh" => Some(Self::Raw),
            fourcc => Self::ALL.into_iter().find(|kind| &kind.fourcc() == fourcc),
        }
    }

    /// Returns the kind of ProRes that a stream contains, or `None` if it is
    /// not ProRes.
    ///
    /// The kind comes from the four-character code in the container. Matroska
    /// files have no such code. In that case, the result is
    /// [`P4444`](Self::P4444) for 4:4:4 pictures and [`Hq`](Self::Hq) for
    /// 4:2:2 pictures.
    pub fn of(parameters: &codec::Parameters) -> Option<Self> {
        if !matches!(parameters.id(), codec::Id::PRORES | codec::Id::PRORES_RAW) {
            return None;
        }
        let tag = match ffmpeg_safe::codec_tag(parameters) {
            0 => crate::open::prores_tag(parameters)?,
            tag => tag,
        };
        Self::of_fourcc(tag.to_le_bytes())
    }

    /// Returns the id of the FFmpeg codec for this kind.
    pub const fn id(self) -> codec::Id {
        match self {
            Self::Raw => codec::Id::PRORES_RAW,
            _ => codec::Id::PRORES,
        }
    }
}

#[cfg(test)]
#[path = "tests/prores.rs"]
mod tests;
