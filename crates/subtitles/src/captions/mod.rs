//! CEA-608 and CEA-708 captions carried in a video's own packets: ATSC
//! A/53 Part 4's `cc_data` in H.264's and HEVC's SEI and in MPEG-2's user
//! data, and MPEG-2's SCTE-20 and DVD forms of 608's. They're read as
//! FFmpeg's decoders read them onto frames (`packet`), without decoding
//! the video, and put in the order the pictures show in (`order`): each
//! pair three bytes, as FFmpeg's `eia_608` decoder takes them, of the
//! first field and of DTVCC packets, which `Cea708` decodes.

mod cea708;
mod order;
mod packet;

pub use cea708::Cea708;
pub use order::Ordered;
pub use packet::{Captions, Kind, Video};
