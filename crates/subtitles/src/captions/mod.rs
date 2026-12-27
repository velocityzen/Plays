//! Reads CEA-608 and CEA-708 closed captions from the packets of a video.
//!
//! Broadcast video carries captions inside the video stream. This module finds
//! them without decoding the video.
//!
//! 1. [`Captions`] reads the captions of each packet, in decoding order.
//! 2. [`Ordered`] puts them in the order in which the pictures show.
//! 3. [`Cea708`] decodes CEA-708 captions to text. FFmpeg can decode CEA-608
//!    captions.
//!
//! The data between these steps consists of triplets. A triplet has three
//! bytes: a byte of flags and two bytes of data. [`Kind`] says which triplets
//! belong to which captions.

mod cea708;
mod order;
mod packet;

pub use cea708::Cea708;
pub use order::Ordered;
pub use packet::{Captions, Kind, Video};
