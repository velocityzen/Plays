//! The kinds of ProRes, as the FourCC of their files names them: a GPU may
//! decode some kinds and not others.

use ffmpeg::codec;
use ffmpeg_next as ffmpeg;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum ProRes {
    Proxy,
    Lt,
    Standard,
    Hq,
    P4444,
    Xq,
    Raw,
}

impl ProRes {
    pub const ALL: [Self; 7] = [
        Self::Proxy,
        Self::Lt,
        Self::Standard,
        Self::Hq,
        Self::P4444,
        Self::Xq,
        Self::Raw,
    ];

    /// Its FourCC, as its files and VideoToolbox name it: RAW's, RAW HQ's
    /// being `aprh`.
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

    /// The kind `fourcc` names.
    pub fn of_fourcc(fourcc: [u8; 4]) -> Option<Self> {
        match &fourcc {
            b"aprh" => Some(Self::Raw),
            fourcc => Self::ALL.into_iter().find(|kind| &kind.fourcc() == fourcc),
        }
    }

    /// The kind of ProRes `parameters` hold, by the FourCC their container
    /// gives, or where it gives none (MKV), as they're decoded: 4444 for
    /// 4:4:4 pictures, 422 HQ for 4:2:2 (`open::prores_tag`).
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

    /// The codec FFmpeg decodes it with.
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
