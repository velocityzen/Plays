use super::*;

#[test]
fn asks_videotoolbox_only_of_av1() {
    let videotoolbox = Kind::AV_HWDEVICE_TYPE_VIDEOTOOLBOX;
    assert!(decodes(codec::Id::HEVC, videotoolbox));
    assert!(decodes(codec::Id::AV1, Kind::AV_HWDEVICE_TYPE_VAAPI));
    // Apple chips from the M3 on.
    let brand = std::process::Command::new("sysctl")
        .args(["-n", "machdep.cpu.brand_string"])
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
        .unwrap_or_default();
    let m = brand
        .strip_prefix("Apple M")
        .and_then(|rest| rest.split(|c: char| !c.is_ascii_digit()).next())
        .and_then(|generation| generation.parse::<u32>().ok());
    if let Some(generation) = m {
        assert_eq!(
            decodes(codec::Id::AV1, videotoolbox),
            generation >= 3,
            "{brand}"
        );
    }
}
