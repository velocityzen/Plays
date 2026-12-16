//! Files put in `ignore/`.

use super::tests::{pq, probed, stream};
use crate::media::tests::made::media;
use serde_json::{Value, json};

#[test]
fn prores_raw_says_how_its_stored_and_what_its_first_frame_develops_into() {
    let Some(path) = crate::testing::ignored("prores/Filmplusgear-ProRes-RAW-testfiles-6.mov")
    else {
        return;
    };
    let probe = probed(&path);
    let raw = stream(&probe, 1);
    assert_eq!(raw["codec"], "prores_raw");
    let video = &raw["video"];
    let stored = [
        &video["width"],
        &video["height"],
        &video["pixel_format"],
        &video["hdr"],
    ];
    assert_eq!(
        stored,
        [
            &json!(4112),
            &json!(2176),
            &json!("bayer_rggb16le"),
            &Value::Null
        ]
    );
    assert_eq!(
        video["developed"],
        json!({
            "width": 4096,
            "height": 2160,
            "pixel_format": "yuv420p10le",
            "bit_depth": 10,
            "matrix": "bt2020nc",
            "primaries": "bt2020",
            "transfer": "smpte2084",
            "range": "limited",
            "hdr": "HDR10",
            "max_cll": 2384,
        })
    );
    // Its sound and timecode develop into nothing, nor does other video.
    assert_eq!(stream(&probe, 0)["video"], Value::Null);
    assert_eq!(stream(&probed(&pq()), 0)["video"]["developed"], Value::Null);

    // Its first frame alone, which a decoder may hold back till the end.
    let one = media(
        "prores-raw-one-frame.mov",
        &[
            "-i",
            path.to_str().unwrap(),
            "-map",
            "0:v",
            "-c",
            "copy",
            "-frames:v",
            "1",
        ],
    );
    let one = probed(&one);
    assert_eq!(stream(&one, 0)["video"]["developed"]["max_cll"], 2384);
}
