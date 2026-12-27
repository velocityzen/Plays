//! The formats of the file that a clip goes in, and the writer of that file.

use std::io::{Cursor, Seek, Write};

use ffmpeg::format::context::{Output, StreamIo};
use ffmpeg::format::stream::Disposition;
use ffmpeg::packet::Ref as _;
use ffmpeg::{Dictionary, Packet, Rational, codec, ffi, format};
use ffmpeg_next as ffmpeg;

use crate::{Error, hvcc};

/// How much FFmpeg gathers before it writes to the file.
const IO_BUFFER: usize = 1024 * 1024;
/// How long the writer waits for a packet of a track that has none, in
/// microseconds: subtitles can be far apart.
const MAX_INTERLEAVED: i64 = 1_000_000;

/// The format of the file that a clip goes in.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum ClipFormat {
    /// MP4, which most players and web sites take.
    Mp4,
    /// QuickTime (MOV), which also holds ProRes.
    Mov,
    /// Matroska (MKV), which holds almost every track.
    Mkv,
}

impl ClipFormat {
    /// Every format, with the preferred one first.
    pub const ALL: [Self; 3] = [Self::Mp4, Self::Mov, Self::Mkv];

    /// Returns the file name extension of a clip, without a dot.
    ///
    /// `video` is `true` if the clip has video. A clip with only sound has the
    /// extension `m4a` or `mka`.
    pub fn extension(self, video: bool) -> &'static str {
        match (self, video) {
            (Self::Mp4, true) => "mp4",
            (Self::Mp4, false) => "m4a",
            (Self::Mov, _) => "mov",
            (Self::Mkv, true) => "mkv",
            (Self::Mkv, false) => "mka",
        }
    }

    /// Returns the format of a file with this extension, in upper or lower
    /// case, or `None` if a clip cannot be such a file.
    pub fn of_extension(extension: &str) -> Option<Self> {
        match extension.to_ascii_lowercase().as_str() {
            "mp4" | "m4v" | "m4a" => Some(Self::Mp4),
            "mov" | "qt" => Some(Self::Mov),
            "mkv" | "mka" => Some(Self::Mkv),
            _ => None,
        }
    }

    /// Returns the name of the format, for a person to read.
    pub fn name(self) -> &'static str {
        match self {
            Self::Mp4 => "MP4",
            Self::Mov => "MOV",
            Self::Mkv => "MKV",
        }
    }

    /// The name of its muxer in FFmpeg.
    fn muxer(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Mov => "mov",
            Self::Mkv => "matroska",
        }
    }

    /// Whether a file in this format can have a track of `parameters`: FFmpeg
    /// writes the header of such a file.
    pub(super) fn holds(self, track: &NewTrack) -> bool {
        let id = track.parameters.id().into();
        // Matroska also holds the codecs of AVI and WAV, by their tags there,
        // which its table does not say.
        let named = self == Self::Mkv
            || with_muxer(self, |muxer| {
                // SAFETY: the muxer is one of FFmpeg's, which it keeps, and the id
                // one of its codecs'. This only looks in the muxer's tables.
                unsafe { ffi::avformat_query_codec(muxer, id, ffi::FF_COMPLIANCE_NORMAL) == 1 }
            });
        // The tables have codecs that the muxer then refuses.
        named && Writer::new(self, Cursor::new(Vec::new()), [track], &About::default()).is_ok()
    }
}

/// `format`'s muxer, as FFmpeg has it, to `ask`. False if this FFmpeg has none.
fn with_muxer(format: ClipFormat, ask: impl FnOnce(*const ffi::AVOutputFormat) -> bool) -> bool {
    let name = std::ffi::CString::new(format.muxer()).expect("no NUL");
    // SAFETY: a name with a NUL at its end. FFmpeg keeps what it returns.
    let muxer = unsafe { ffi::av_guess_format(name.as_ptr(), std::ptr::null(), std::ptr::null()) };
    !muxer.is_null() && ask(muxer)
}

/// A track to write.
#[derive(Clone)]
pub(super) struct NewTrack {
    pub(super) parameters: codec::Parameters,
    /// The time base of the packets it is given.
    pub(super) time_base: Rational,
    /// Its frames a second, where that is known.
    pub(super) frame_rate: Option<Rational>,
    /// The width of its pixels divided by their height, where its file says
    /// so.
    pub(super) pixels: Option<Rational>,
    pub(super) disposition: Disposition,
    /// Its tags, such as its language and its title.
    pub(super) tags: Vec<(String, String)>,
}

/// What a file says of itself, beside its tracks.
#[derive(Clone, Default)]
pub(super) struct About {
    pub(super) tags: Vec<(String, String)>,
    pub(super) chapters: Vec<Chapter>,
}

/// A chapter, with its times in the clip in seconds.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Chapter {
    pub(super) from: f64,
    pub(super) to: f64,
    pub(super) title: String,
}

/// Writes the packets of a clip's tracks to its file.
pub(super) struct Writer {
    output: Output,
    tracks: Vec<Written>,
}

/// A track being written.
struct Written {
    /// The time base of the packets it is given.
    time_base: Rational,
    /// When its last packet is decoded, in the time base of the file.
    decoded: Option<i64>,
}

fn failed(what: &str) -> impl Fn(ffmpeg::Error) -> Error + '_ {
    move |err| Error::Mux(format!("{what}: {err}"))
}

impl Writer {
    /// Creates a writer, and writes the header of the file.
    ///
    /// # Errors
    ///
    /// Returns an error if the format cannot have one of the tracks, or if
    /// `file` cannot be written to.
    pub(super) fn new<'a>(
        format: ClipFormat,
        file: impl Write + Seek + Send + 'static,
        tracks: impl IntoIterator<Item = &'a NewTrack>,
        about: &About,
    ) -> Result<Self, Error> {
        let making = failed("can't make the file");
        let io = StreamIo::from_write_seek_with_capacity(file, IO_BUFFER).map_err(&making)?;
        let mut output =
            format::output_to_stream(io, None, Some(format.muxer())).map_err(&making)?;
        // SAFETY: the context is open, and these are its plain numbers.
        unsafe {
            let context = output.as_mut_ptr();
            // FFmpeg writes how Dolby Vision is coded only so.
            (*context).strict_std_compliance = ffi::FF_COMPLIANCE_UNOFFICIAL;
            (*context).max_interleave_delta = MAX_INTERLEAVED;
        }
        let mut written = Vec::new();
        for track in tracks {
            add(&mut output, format, track)?;
            written.push(Written {
                time_base: track.time_base,
                decoded: None,
            });
        }
        output.set_metadata(dictionary(&about.tags));
        for (index, chapter) in about.chapters.iter().enumerate() {
            let ms = |seconds: f64| (seconds * 1000.0).round() as i64;
            let (from, to) = (ms(chapter.from), ms(chapter.to));
            (output.add_chapter(index as i64, (1, 1000), from, to, &chapter.title))
                .map_err(&making)?;
        }
        output.write_header().map_err(&making)?;
        Ok(Self {
            output,
            tracks: written,
        })
    }

    /// Writes a packet of the track with this index, in the order in which
    /// the tracks were given. Its times are in the time base of the track.
    ///
    /// # Errors
    ///
    /// Returns an error if the file cannot be written to, for example because
    /// the disk is full.
    pub(super) fn write(&mut self, mut packet: Packet, index: usize) -> Result<(), Error> {
        let time_base = (self.output.stream(index)).map(|stream| stream.time_base());
        // SAFETY: the packet is valid, and this is one of its plain numbers.
        let beside = unsafe { (*packet.as_ptr()).side_data_elems };
        if packet.size() == 0 && beside == 0 {
            return Ok(());
        }
        let (Some(track), Some(time_base)) = (self.tracks.get_mut(index), time_base) else {
            return Err(Error::Mux(format!("no track {index}")));
        };
        packet.rescale_ts(track.time_base, time_base);
        // Two packets can come to the same time in a coarser time base, which
        // MP4 does not take.
        if let (Some(dts), Some(last)) = (packet.dts(), track.decoded)
            && dts <= last
        {
            packet.set_dts(Some(last + 1));
        }
        if let (Some(pts), Some(dts)) = (packet.pts(), packet.dts())
            && pts < dts
        {
            packet.set_pts(Some(dts));
        }
        track.decoded = packet.dts().or(track.decoded);
        packet.set_stream(index);
        packet.set_position(-1);
        (packet.write_interleaved(&mut self.output)).map_err(failed("can't write the file"))
    }

    /// Writes the end of the file.
    ///
    /// # Errors
    ///
    /// Returns an error if the file cannot be written to.
    pub(super) fn finish(mut self) -> Result<(), Error> {
        (self.output.write_trailer()).map_err(failed("can't write the end of the file"))
    }
}

/// Add `track` to `output`, a file in `format`.
fn add(output: &mut Output, format: ClipFormat, track: &NewTrack) -> Result<(), Error> {
    let adding = failed("can't add a track");
    let mut stream = (output.add_stream(None::<ffmpeg::Codec>)).map_err(&adding)?;
    stream.set_parameters(track.parameters.clone());
    stream.set_time_base(track.time_base);
    if let Some(rate) = track.frame_rate {
        stream.set_rate(rate);
        stream.set_avg_frame_rate(rate);
    }
    stream.set_metadata(dictionary(&track.tags));
    // SAFETY: the stream is the output's own, just added, with parameters of
    // its own. Its muxer's table of tags is FFmpeg's.
    unsafe {
        let stream = stream.as_mut_ptr();
        let parameters = (*stream).codecpar;
        (*stream).disposition = track.disposition.bits();
        if let Some(pixels) = track.pixels {
            (*stream).sample_aspect_ratio = pixels.into();
            (*parameters).sample_aspect_ratio = pixels.into();
        }
        let tags = (*(*output.as_ptr()).oformat).codec_tag;
        // A tag of another format means nothing in this one.
        let known = !tags.is_null()
            && ffi::av_codec_get_id(tags, (*parameters).codec_tag) == (*parameters).codec_id;
        if !known {
            (*parameters).codec_tag = 0;
        }
        if !known
            && format != ClipFormat::Mkv
            && (*parameters).codec_id == ffi::AVCodecID::AV_CODEC_ID_HEVC
        {
            (*parameters).codec_tag = u32::from_le_bytes(hevc_tag(&track.parameters));
        }
    }
    Ok(())
}

/// The tag of HEVC video in MP4. Apple's players take it only with the first
/// two, which say that the header has the parameter sets.
fn hevc_tag(parameters: &codec::Parameters) -> [u8; 4] {
    if hvcc::lacks_parameter_sets(ffmpeg_safe::extradata(parameters)) {
        return *b"hev1";
    }
    match ffmpeg_safe::DolbyVision::of(parameters) {
        // It shows nothing right without its Dolby Vision.
        Some(vision) if vision.compatibility == 0 => *b"dvh1",
        _ => *b"hvc1",
    }
}

fn dictionary(tags: &[(String, String)]) -> Dictionary<'static> {
    let mut dictionary = Dictionary::new();
    for (key, value) in tags {
        dictionary.set(key, value);
    }
    dictionary
}

#[cfg(test)]
#[path = "tests/format.rs"]
mod tests;
