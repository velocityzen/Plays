use super::*;

/// Ten frames of HEVC with alpha, as VideoToolbox makes it: a second
/// layer, its parameter sets in the `hvcC` and its slices in every packet.
pub(in crate::media::decoder) fn two_layer_media() -> std::path::PathBuf {
    media(
        "ten-frames-hevc-alpha.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=10:duration=1,format=bgra",
            "-c:v",
            "hevc_videotoolbox",
            "-alpha_quality",
            "0.75",
            "-tag:v",
            "hvc1",
        ],
    )
}

#[test]
fn hevc_of_two_layers_is_given_its_base_layer_alone() {
    let mut input = ffmpeg_safe::input_file(&two_layer_media()).unwrap();
    let parameters = input.stream(0).unwrap().parameters();
    let layers = |data: &[u8], framing| {
        let mut layers: Vec<u8> = units(data, framing)
            .unwrap()
            .into_iter()
            .map(layer)
            .collect();
        layers.dedup();
        layers
    };
    let (base, kept) = BaseLayer::of(&parameters).unwrap();
    assert_eq!(base.framing, Framing::Sized(4));
    let all_units = |record: &[u8]| -> Vec<Vec<u8>> {
        let mut rest = &record[23..];
        let mut all = Vec::new();
        while let Some((&[_, high, low], after)) = rest.split_first_chunk::<3>() {
            rest = after;
            for _ in 0..u16::from_be_bytes([high, low]) {
                let (&size, after) = rest.split_first_chunk::<2>().unwrap();
                let (unit, after) = after.split_at(usize::from(u16::from_be_bytes(size)));
                all.push(unit.to_vec());
                rest = after;
            }
        }
        all
    };
    let before = all_units(ffmpeg_safe::extradata(&parameters));
    let after = all_units(ffmpeg_safe::extradata(&kept));
    assert!(before.iter().any(|unit| layer(unit) == 1), "a second layer");
    let base_units: Vec<_> = before.into_iter().filter(|unit| layer(unit) == 0).collect();
    assert_eq!(after, base_units);

    let mut count = 0;
    for (_, packet) in input.packets() {
        let data = packet.data().unwrap();
        assert!(layers(data, base.framing).contains(&1), "in every packet");
        let kept = base.packet(&packet).unwrap();
        assert_eq!(layers(kept.data().unwrap(), base.framing), [0]);
        assert_eq!(
            (
                kept.pts(),
                kept.dts(),
                kept.duration(),
                kept.flags(),
                kept.stream()
            ),
            (
                packet.pts(),
                packet.dts(),
                packet.duration(),
                packet.flags(),
                packet.stream()
            )
        );
        count += 1;
    }
    assert_eq!(count, 10);
}
