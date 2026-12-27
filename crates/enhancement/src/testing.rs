//! Dolby Vision profile 7 files and metadata for tests.
//!
//! The files are made from two HEVC videos, which the program `ffmpeg`
//! creates. They are kept in the folder `enhancement-tests` of the temporary
//! folder. A file is created again only if its recipe changes. This is safe
//! for tests that run at the same time.

use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use ffmpeg_next::Rational;

/// Writes single bits, with the most significant bit first, as in an RPU.
#[derive(Default)]
pub struct Bits {
    bytes: Vec<u8>,
    /// Bits taken in the last byte, 0 when it's full or there's none.
    used: u32,
}

impl Bits {
    /// Writes the lowest `bits` bits of `value`. The maximum is 64 bits.
    pub fn put(&mut self, value: u64, bits: u32) {
        for bit in (0..bits).rev() {
            if self.used == 0 {
                self.bytes.push(0);
            }
            let last = self.bytes.last_mut().unwrap();
            *last |= (((value >> bit) & 1) as u8) << (7 - self.used);
            self.used = (self.used + 1) % 8;
        }
    }

    /// Writes an unsigned number in the Exp-Golomb code, which uses fewer bits
    /// for small numbers.
    pub fn ue(&mut self, value: u64) {
        let coded = value + 1;
        let bits = u64::BITS - coded.leading_zeros();
        self.put(0, bits - 1);
        self.put(coded, bits);
    }

    /// Exp-Golomb, signed.
    fn se(&mut self, value: i64) {
        let magnitude = value.unsigned_abs();
        self.ue(if value > 0 {
            2 * magnitude - 1
        } else {
            2 * magnitude
        });
    }

    /// Writes a coefficient that has [`DENOM`] bits of fraction.
    ///
    /// The integer part comes first in the Exp-Golomb code, and then the
    /// fraction. `signed` is whether the field accepts negative numbers.
    ///
    /// # Panics
    ///
    /// Panics if `value` is negative and `signed` is `false`.
    pub fn coefficient(&mut self, value: i64, signed: bool) {
        let whole = value >> DENOM;
        if signed {
            self.se(whole);
        } else {
            self.ue(whole.try_into().unwrap());
        }
        self.put((value & ((1 << DENOM) - 1)).cast_unsigned(), DENOM);
    }

    fn align(&mut self) {
        if self.used > 0 {
            self.put(0, 8 - self.used);
        }
    }
}

/// The number of fraction bits in the coefficients of the test RPU.
pub const DENOM: u32 = 23;

/// CRC-32/MPEG-2, which an RPU ends with.
fn crc32(bytes: &[u8]) -> u32 {
    bytes.iter().fold(u32::MAX, |mut crc, &byte| {
        crc ^= u32::from(byte) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 == 0 {
                crc << 1
            } else {
                (crc << 1) ^ 0x04c1_1db7
            };
        }
        crc
    })
}

/// Returns a profile 7 RPU as an HEVC NAL unit of type 62.
///
/// The RPU is for two 10-bit layers. It adds a quarter of the full range to
/// the luma, and does not change the chroma. The enhancement layer adds about
/// 1/16 of the distance between its sample value and 512. `source_max_pq` is
/// the peak of the mastering display as a 12-bit PQ value.
pub fn rpu_nal(source_max_pq: u16) -> Vec<u8> {
    let mut bits = Bits::default();
    // The header: type 2, format 18, profile 1, level 0, then the sequence:
    // fixed point, normalized, limited range, 10-bit layers, 12-bit master.
    bits.put(2, 6);
    bits.put(18, 11);
    bits.put(1, 4);
    bits.put(0, 4);
    for (value, width) in [(1, 1), (0, 1), (0, 2)] {
        bits.put(value, width);
    }
    bits.ue(u64::from(DENOM));
    bits.put(1, 2);
    bits.put(0, 1);
    for depth in [10, 10, 12] {
        bits.ue(depth - 8);
    }
    // No filters, no compression, a residual; metadata, all of it anew.
    for (value, width) in [(0, 1), (0, 3), (0, 1), (0, 1), (1, 1), (0, 1)] {
        bits.put(value, width);
    }
    // Mapping 0, in Y'CbCr 4:2:0: each component one piece over all codes.
    for _ in 0..3 {
        bits.ue(0);
    }
    for _ in 0..3 {
        bits.ue(0);
        bits.put(0, 10);
        bits.put(1023, 10);
    }
    // Dequantized linearly with a dead zone, over all codes, in one
    // partition.
    bits.put(0, 3);
    bits.put(0, 10);
    bits.put(1023, 10);
    bits.ue(0);
    bits.ue(0);
    // First-order polynomials, not interpolated: a quarter and x for
    // luma, x for chroma.
    for constant in [1 << (DENOM - 2), 0, 0] {
        bits.ue(0);
        bits.ue(0);
        bits.put(0, 1);
        bits.coefficient(constant, true);
        bits.coefficient(1 << DENOM, true);
    }
    // Around 512, a sixteenth of a 10-bit code a code, at most an eighth
    // of the range, no dead zone.
    for _ in 0..3 {
        bits.put(512, 10);
        for coefficient in [1 << (DENOM - 3), 1 << (DENOM - 14), 0] {
            bits.coefficient(coefficient, false);
        }
    }
    // Display management: ids, no scene cut, BT.2020's matrices, PQ.
    bits.ue(0);
    bits.ue(0);
    bits.ue(0);
    for value in [
        9575u64, 0, 13802, 9575, 0xfe9c, 0xfaa8, 9575, 17610, 0, // Y'CbCr to RGB
    ] {
        bits.put(value, 16);
    }
    for _ in 0..3 {
        bits.put(0, 32);
    }
    for value in [7222u64, 8771, 390, 2654, 12430, 1300, 0, 422, 15962] {
        bits.put(value, 16);
    }
    bits.put(65535, 16);
    bits.put(0, 16);
    bits.put(0, 16);
    bits.put(0, 32);
    bits.put(12, 5);
    bits.put(0, 2);
    bits.put(0, 2);
    bits.put(0, 2);
    bits.put(62, 12);
    bits.put(u64::from(source_max_pq), 12);
    bits.put(42, 10);
    // No extension blocks.
    bits.ue(0);
    rpu_unit(bits)
}

/// Completes an RPU and returns it as an HEVC NAL unit of type 62.
///
/// `bits` contains the RPU without its checksum. The function adds the
/// padding, the checksum and the header.
pub fn rpu_unit(mut bits: Bits) -> Vec<u8> {
    bits.align();
    let crc = crc32(&bits.bytes);
    let mut payload = vec![0x19];
    payload.extend(bits.bytes);
    payload.extend(crc.to_be_bytes());
    payload.push(0x80);
    // A NAL unit's header, then its payload with emulation prevention.
    let mut nal = vec![62 << 1, 1];
    let mut zeros = 0;
    for byte in payload {
        if zeros == 2 && byte <= 3 {
            nal.push(3);
            zeros = 0;
        }
        nal.push(byte);
        zeros = if byte == 0 { zeros + 1 } else { 0 };
    }
    nal
}

/// Where the files made for the tests are kept.
fn folder() -> PathBuf {
    std::env::temp_dir().join("enhancement-tests")
}

/// Creates the file `name` with `ffmpeg` and the arguments `args`, and returns
/// its path.
///
/// The path of the output file is added after `args`. A file that already
/// exists with the same arguments is not created again.
///
/// # Panics
///
/// Panics if `ffmpeg` is not installed or cannot create the file.
pub fn media(name: &str, args: &[&str]) -> PathBuf {
    made_in(&folder(), name, &format!("ffmpeg {args:?}"), |out| {
        let output = Command::new("ffmpeg")
            .args(["-nostdin", "-hide_banner", "-loglevel", "error", "-y"])
            .args(args)
            .arg(out)
            .output()
            .map_err(|err| {
                format!("`ffmpeg` isn't installed ({err}), and the tests make their media with it")
            })?;
        if output.status.success() {
            Ok(())
        } else {
            Err(format!(
                "`ffmpeg` couldn't make {name}: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ))
        }
    })
}

/// Creates the file `name` in `folder` with the function `make`, and returns
/// its path.
///
/// If the file already exists with the same `recipe`, it is not created again.
/// The recipe is a text that describes how the file is made. It is kept in a
/// second file with the additional extension `made`.
///
/// `make` gets a temporary path with the same extension. The complete file is
/// then moved to its final path. If several tests need the file at the same
/// time, one creates it and the others wait.
///
/// # Panics
///
/// Panics if `make` returns an error, or if the folder or the files cannot be
/// written.
pub fn made_in(
    folder: &Path,
    name: &str,
    recipe: &str,
    make: impl FnOnce(&Path) -> Result<(), String>,
) -> PathBuf {
    ffmpeg_next::init().unwrap();
    fs::create_dir_all(folder).unwrap();
    let path = folder.join(name);
    let mut how = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_added_extension("made"))
        .unwrap();
    how.lock().unwrap();
    let mut was = String::new();
    how.read_to_string(&mut was).unwrap();
    if was == recipe && path.exists() {
        return path;
    }
    static MADE: AtomicUsize = AtomicUsize::new(0);
    let making = folder.join(format!(
        ".making-{}-{}-{name}",
        std::process::id(),
        MADE.fetch_add(1, Ordering::Relaxed)
    ));
    if let Err(err) = make(&making) {
        fs::remove_file(&making).ok();
        panic!("{err}");
    }
    fs::rename(&making, &path).unwrap();
    how.set_len(0).unwrap();
    how.rewind().unwrap();
    how.write_all(recipe.as_bytes()).unwrap();
    path
}

/// Returns ten frames of 10-bit HEVC video with the PQ curve and BT.2020
/// colors, like a base layer.
///
/// The maximum brightness is 1,000 nits. The video has no B-frames, so all
/// frames are stored in the order in which they are shown.
pub fn pq_media() -> PathBuf {
    media(
        "ten-frames-pq.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=10:duration=1",
            "-c:v",
            "libx265",
            "-x265-params",
            "log-level=error:bframes=0:max-cll=1000,400:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc",
            "-pix_fmt",
            "yuv420p10le",
        ],
    )
}

/// The same frames negated, losslessly, with their parameter sets in the
/// keyframe: an enhancement layer that looks nothing like its base layer,
/// in more bits.
fn negated_media() -> PathBuf {
    media(
        "ten-frames-negated.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=10:duration=1",
            "-vf",
            "negate",
            "-c:v",
            "libx265",
            "-x265-params",
            "log-level=error:bframes=0:lossless=1:repeat-headers=1",
            "-pix_fmt",
            "yuv420p10le",
        ],
    )
}

/// The place of the enhancement layer in a test file.
#[derive(Clone, Copy, Debug)]
pub enum Layout {
    /// In its own track, which comes first and has a different time base.
    TwoTracks,
    /// In the track of the base layer.
    OneTrack,
    /// In no track, although the configuration of the video track says that it
    /// is there.
    Missing,
}

/// Returns a Dolby Vision profile 7 file with the given layout.
///
/// The base layer is the video of [`pq_media`]. The enhancement layer is the
/// same video with inverted colors. Each picture has the RPU of [`rpu_nal`]
/// with a peak of 4,000 nits. The RPU is in the track of the enhancement
/// layer, or in the only track. In the composed picture, the luma is higher by
/// about a quarter of the full range.
///
/// # Panics
///
/// Panics if `ffmpeg` is not installed, or if a file cannot be created.
pub fn profile_7_media(layout: Layout) -> PathBuf {
    let (base, layer) = (pq_media(), negated_media());
    // Made again when either is.
    let recipes = [&base, &layer]
        .map(|path| std::fs::read_to_string(path.with_added_extension("made")).unwrap());
    made_in(
        &folder(),
        &format!("profile-7-{layout:?}.mp4"),
        &format!("{recipes:?} as profile 7, {layout:?}, a sixteenth of the layer"),
        |out| profile_7(&base, &layer, layout, out).map_err(|err| err.to_string()),
    )
}

/// Adds a Dolby Vision configuration to the parameters of a stream.
///
/// `record` contains the bytes of the FFmpeg structure
/// `AVDOVIDecoderConfigurationRecord`.
///
/// # Panics
///
/// Panics if FFmpeg has no memory for the configuration.
pub fn set_dovi_configuration(
    stream: &mut ffmpeg_next::format::stream::StreamMut,
    record: [u8; 9],
) {
    use ffmpeg_next::ffi;

    // SAFETY: the stream's parameters are valid; FFmpeg makes the side
    // data as big as asked, owned by them.
    unsafe {
        let raw = (*stream.as_mut_ptr()).codecpar;
        let side = ffi::av_packet_side_data_new(
            &mut (*raw).coded_side_data,
            &mut (*raw).nb_coded_side_data,
            ffi::AVPacketSideDataType::AV_PKT_DATA_DOVI_CONF,
            record.len(),
            0,
        );
        assert!(!side.is_null());
        std::ptr::copy_nonoverlapping(record.as_ptr(), (*side).data, record.len());
    }
}

/// Reads the first stream of a file, and returns its parameters, its time base
/// and the packets.
///
/// The packets of all streams are included, so use a file with only one
/// stream.
///
/// # Errors
///
/// Returns an error if FFmpeg cannot open the file.
///
/// # Panics
///
/// Panics if the file has no stream.
pub fn video_packets(
    path: &std::path::Path,
) -> Result<
    (
        ffmpeg_next::codec::Parameters,
        Rational,
        Vec<ffmpeg_next::Packet>,
    ),
    ffmpeg_next::Error,
> {
    let mut input = ffmpeg_safe::input_file(path)?;
    let (parameters, time_base) = {
        let stream = input.stream(0).unwrap();
        (stream.parameters(), stream.time_base())
    };
    let packets = input.packets().map(|(_, packet)| packet).collect();
    Ok((parameters, time_base, packets))
}

/// The NAL units of an MP4 packet, each after its 4-byte length.
fn nal_units(mut data: &[u8]) -> Vec<&[u8]> {
    let mut units = Vec::new();
    while let Some((length, rest)) = data.split_first_chunk::<4>() {
        let (unit, after) = rest.split_at(u32::from_be_bytes(*length) as usize);
        units.push(unit);
        data = after;
    }
    units
}

/// Returns a copy of `packet` with additional NAL units at the end.
///
/// The packet must have the MP4 format, with the length of each NAL unit in 4
/// bytes before it. The copy has the same times and flags.
///
/// # Panics
///
/// Panics if `packet` has no data.
pub fn appended(packet: &ffmpeg_next::Packet, units: &[Vec<u8>]) -> ffmpeg_next::Packet {
    let mut data = packet.data().unwrap().to_vec();
    for unit in units {
        data.extend(u32::try_from(unit.len()).unwrap().to_be_bytes());
        data.extend(unit);
    }
    let mut with = ffmpeg_next::Packet::copy(&data);
    with.set_pts(packet.pts());
    with.set_dts(packet.dts());
    with.set_duration(packet.duration());
    with.set_flags(packet.flags());
    with
}

/// `base` and `layer`'s videos as Dolby Vision profile 7's two layers, laid
/// out so, into `to`.
fn profile_7(
    base: &std::path::Path,
    layer: &std::path::Path,
    layout: Layout,
    to: &std::path::Path,
) -> Result<(), ffmpeg_next::Error> {
    use ffmpeg_next::{codec, ffi};

    let (base_parameters, base_time_base, base_packets) = video_packets(base)?;
    let (layer_parameters, layer_time_base, layer_packets) = video_packets(layer)?;
    assert_eq!(base_packets.len(), layer_packets.len());
    let rpu = rpu_nal(3696);
    // Profile 7, an RPU, and the layers each track has.
    let record = |enhancement: u8, base: u8| [1u8, 0, 7, 6, 1, enhancement, base, 6, 0];
    let tracks = match layout {
        Layout::TwoTracks => vec![
            (
                &layer_parameters,
                Rational::new(1, 90_000),
                Some(record(1, 0)),
            ),
            (&base_parameters, base_time_base, None),
        ],
        Layout::OneTrack | Layout::Missing => {
            vec![(&base_parameters, base_time_base, Some(record(1, 1)))]
        }
    };
    let mut output = ffmpeg_next::format::output(to)?;
    for (parameters, time_base, record) in tracks {
        let mut stream = output.add_stream(ffmpeg_next::encoder::find(codec::Id::None))?;
        stream.set_parameters(parameters.clone());
        stream.set_time_base(time_base);
        // SAFETY: the stream's parameters are valid.
        unsafe { (*(*stream.as_mut_ptr()).codecpar).codec_tag = 0 };
        if let Some(record) = record {
            set_dovi_configuration(&mut stream, record);
        }
    }
    // MP4 keeps a Dolby Vision configuration only so.
    // SAFETY: setting a field of a valid context.
    unsafe { (*output.as_mut_ptr()).strict_std_compliance = ffi::FF_COMPLIANCE_UNOFFICIAL };
    output.write_header()?;
    let time_bases: Vec<_> = output.streams().map(|s| s.time_base()).collect();
    for (base, layer) in base_packets.iter().zip(&layer_packets) {
        let written = match layout {
            Layout::TwoTracks => vec![
                (appended(layer, std::slice::from_ref(&rpu)), layer_time_base),
                (base.clone(), base_time_base),
            ],
            Layout::OneTrack | Layout::Missing => {
                // The enhancement layer's units, each in one of type 63.
                let mut units: Vec<Vec<u8>> = match layout {
                    Layout::OneTrack => nal_units(layer.data().unwrap())
                        .into_iter()
                        .map(|unit| [&[63 << 1, 1], unit].concat())
                        .collect(),
                    _ => Vec::new(),
                };
                units.push(rpu.clone());
                vec![(appended(base, &units), base_time_base)]
            }
        };
        for (index, (mut packet, from)) in written.into_iter().enumerate() {
            packet.set_stream(index);
            packet.rescale_ts(from, time_bases[index]);
            packet.set_position(-1);
            packet.write_interleaved(&mut output)?;
        }
    }
    output.write_trailer()
}

#[cfg(test)]
#[path = "tests/testing.rs"]
mod tests;
