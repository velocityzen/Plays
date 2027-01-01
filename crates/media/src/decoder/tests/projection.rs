use std::io::Cursor;

use subtitles::testing::mp4_box;

use super::super::tests::decoding;
use super::super::{Decoders, open_input};
use super::*;
use crate::certificates::Certificates;
use crate::mesh::tests::{HALF, covering};
use crate::source::Source;

/// A yaw, a pitch and a roll.
const POSE: [f32; 3] = [10., -20.5, 30.25];

/// What a mesh of the front half, turned by `turned`, says.
fn half(turned: [f32; 3]) -> Option<Spherical> {
    let covers = HALF;
    Some(Spherical {
        projection: SphericalProjection::Equirectangular { covers },
        turned,
    })
}

/// A `proj` box of an MP4 file with a mesh of the front half in a box called
/// `name`.
fn proj(name: &[u8; 4]) -> Vec<u8> {
    let pose = POSE.map(|angle| ((angle * 65_536.) as i32).to_be_bytes());
    let header = [&[0; 4][..], &pose.concat()].concat();
    let boxes = [mp4_box(b"prhd", &header), mp4_box(name, &covering(HALF))];
    mp4_box(b"proj", &boxes.concat())
}

/// A track of an MP4 file whose handler is `handler`, with `boxes` at the end
/// of its description.
fn trak(handler: &[u8; 4], boxes: &[u8]) -> Vec<u8> {
    let entry = mp4_box(b"avc1", &[&[0; VIDEO_FIELDS][..], boxes].concat());
    let stsd = mp4_box(b"stsd", &[&[0, 0, 0, 0, 0, 0, 0, 1][..], &entry].concat());
    let minf = mp4_box(b"minf", &mp4_box(b"stbl", &stsd));
    let hdlr = mp4_box(b"hdlr", &[&[0; 8][..], handler, &[0; 13]].concat());
    mp4_box(b"trak", &mp4_box(b"mdia", &[hdlr, minf].concat()))
}

/// An MP4 file of `traks`, with its media before or after them.
fn mp4(traks: &[Vec<u8>], media_first: bool) -> Vec<u8> {
    let moov = mp4_box(b"moov", &traks.concat());
    let mdat = mp4_box(b"mdat", &[0; 100]);
    let rest = if media_first {
        [mdat, moov]
    } else {
        [moov, mdat]
    };
    [mp4_box(b"ftyp", b"isom\0\0\0\0"), rest.concat()].concat()
}

/// An MP4 file of one video track with a mesh of the front half.
pub(super) fn mp4_of_half() -> Vec<u8> {
    let video = mp4_box(
        b"sv3d",
        &[mp4_box(b"svhd", &[0; 5]), proj(b"mshp")].concat(),
    );
    mp4(&[trak(b"vide", &video)], false)
}

/// An element of a Matroska file.
fn element(id: u32, content: &[u8]) -> Vec<u8> {
    let bytes = id.to_be_bytes();
    let id = &bytes[bytes.iter().position(|byte| *byte != 0).unwrap()..];
    let size = (content.len() as u64 | 1 << 56).to_be_bytes();
    [id, &size, content].concat()
}

/// A `Projection` element of the type `kind` with a mesh of the front half,
/// turned by `POSE`.
fn projection(kind: u8) -> Vec<u8> {
    let pose = [
        // Of both lengths that a file can have.
        element(id::POSE[0], &POSE[0].to_be_bytes()),
        element(id::POSE[1], &f64::from(POSE[1]).to_be_bytes()),
        element(id::POSE[2], &POSE[2].to_be_bytes()),
    ];
    let content = [
        element(id::PROJECTION_TYPE, &[kind]),
        element(id::PROJECTION_PRIVATE, &covering(HALF)),
        pose.concat(),
    ];
    element(id::PROJECTION, &content.concat())
}

/// A video track of a Matroska file, 64×64, with `elements` in its `Video`
/// element.
fn video(elements: &[u8]) -> Vec<u8> {
    let size = [element(0xB0, &[64]), element(0xBA, &[64])].concat();
    let content = [
        element(0xD7, &[1]),
        element(0x73C5, &[1]),
        element(0x83, &[1]),
        element(0x86, b"V_VP8"),
        element(id::VIDEO, &[&size, elements].concat()),
    ];
    element(id::TRACK, &content.concat())
}

/// A Matroska file of `tracks`.
fn matroska(tracks: &[Vec<u8>]) -> Vec<u8> {
    let segment = [
        element(0x1549_A966, &element(0x2A_D7B1, &[0x0F, 0x42, 0x40])),
        element(id::TRACKS, &tracks.concat()),
        element(id::CLUSTER, &element(0xE7, &[0])),
    ];
    let head = element(0x1A45_DFA3, &element(0x4282, b"webm"));
    [head, element(id::SEGMENT, &segment.concat())].concat()
}

/// A Matroska file of one video track with a mesh of the front half.
pub(super) fn matroska_of_half() -> Vec<u8> {
    matroska(&[video(&projection(MESH))])
}

fn read_mp4(file: &[u8]) -> Vec<Option<Spherical>> {
    in_mp4(&mut Cursor::new(file))
}

fn read_matroska(file: &[u8]) -> Vec<Option<Spherical>> {
    in_matroska(&mut Cursor::new(file))
}

#[test]
fn an_mp4_files_mesh_is_read_wherever_its_media_is() {
    for name in [b"mshp", b"ytmp"] {
        let video = trak(b"vide", &mp4_box(b"sv3d", &proj(name)));
        for media_first in [false, true] {
            let file = mp4(std::slice::from_ref(&video), media_first);
            assert_eq!(read_mp4(&file), [half(POSE)]);
        }
    }
}

#[test]
fn each_video_track_of_an_mp4_file_has_its_own() {
    let sphere = mp4_box(b"sv3d", &proj(b"mshp"));
    let tracks = [
        trak(b"soun", &sphere),
        trak(b"vide", &[]),
        trak(b"text", &[]),
        trak(b"vide", &sphere),
    ];
    assert_eq!(read_mp4(&mp4(&tracks, false)), [None, half(POSE)]);
}

#[test]
fn an_mp4_file_without_a_whole_mesh_says_nothing() {
    let equi = mp4_box(b"equi", &[0; 20]);
    let header = mp4_box(b"prhd", &[0; 16]);
    let mesh = mp4_box(b"mshp", &covering(HALF));
    for boxes in [
        Vec::new(),
        mp4_box(b"sv3d", &[]),
        // Of a kind that FFmpeg reads.
        mp4_box(b"sv3d", &mp4_box(b"proj", &[&header[..], &equi].concat())),
        // Not turned in a way that it says.
        mp4_box(b"sv3d", &mp4_box(b"proj", &mesh)),
        mp4_box(
            b"sv3d",
            &mp4_box(b"proj", &[mp4_box(b"prhd", &[0; 8]), mesh.clone()].concat()),
        ),
    ] {
        assert_eq!(read_mp4(&mp4(&[trak(b"vide", &boxes)], false)), [None]);
    }
    assert_eq!(read_mp4(&mp4(&[], false)), []);
    assert_eq!(read_mp4(b"no MP4 file at all"), []);
}

#[test]
fn a_matroska_files_mesh_is_read() {
    assert_eq!(read_matroska(&matroska_of_half()), [half(POSE)]);
    // Of a live recording, whose segment does not say how long it is.
    let mut live = matroska_of_half();
    let segment = id::SEGMENT.to_be_bytes();
    let at = live.windows(4).position(|bytes| bytes == segment).unwrap() + 4;
    live[at..at + 8].copy_from_slice(&[1, 255, 255, 255, 255, 255, 255, 255]);
    assert_eq!(read_matroska(&live), [half(POSE)]);
    // Without the angles, it is not turned.
    let content = [
        element(id::PROJECTION_TYPE, &[MESH]),
        element(id::PROJECTION_PRIVATE, &covering(HALF)),
    ];
    let straight = video(&element(id::PROJECTION, &content.concat()));
    assert_eq!(read_matroska(&matroska(&[straight])), [half([0.; 3])]);
}

#[test]
fn a_matroska_file_without_a_mesh_says_nothing() {
    let sound = element(id::TRACK, &element(0x83, &[2]));
    let tracks = [sound, video(&[]), video(&projection(1))];
    assert_eq!(read_matroska(&matroska(&tracks)), [None, None]);
    assert_eq!(read_matroska(&matroska(&[])), []);
    assert_eq!(read_matroska(b"no Matroska file"), []);
    // The media data is not searched for tracks after it.
    let late = [
        element(id::CLUSTER, &[]),
        element(id::TRACKS, &video(&projection(MESH))),
    ];
    assert_eq!(read_matroska(&element(id::SEGMENT, &late.concat())), []);
}

/// What `Decoders` has for the only stream of a file with `bytes`.
fn opened(name: &str, bytes: &[u8]) -> Option<Spherical> {
    let folder = crate::testing::test_folder("projection");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    std::fs::write(&path, bytes).unwrap();
    let source = Source::File(path);
    let input = open_input(&source, &Certificates::default(), None, || false).unwrap();
    let decoders = Decoders::new(
        &input,
        decoding(None, false),
        &source,
        crate::frame_cache::Place::of_its_own(),
    );
    assert_eq!(decoders.streams.len(), 1);
    decoders.streams[0].immersive.spherical
}

#[test]
fn the_stream_of_a_track_gets_what_its_mesh_says() {
    assert_eq!(opened("half.webm", &matroska_of_half()), half(POSE));
    let flat = matroska(&[video(&[])]);
    assert_eq!(opened("flat.webm", &flat), None);
    // What FFmpeg reads itself stays.
    let whole = element(id::PROJECTION, &element(id::PROJECTION_TYPE, &[1]));
    let covers = [0., 0., 1., 1.];
    let expected = Spherical {
        projection: SphericalProjection::Equirectangular { covers },
        turned: [0.; 3],
    };
    let file = matroska(&[video(&whole)]);
    assert_eq!(opened("whole.webm", &file), Some(expected));
}
