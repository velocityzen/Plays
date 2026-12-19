use crate::settings::Settings;

#[test]
fn reads_the_audio_output() {
    let settings = Settings::default();
    assert_eq!(settings.audio_output.device, None);
    assert!(settings.audio_output.wait_for_device);
    let settings: Settings = serde_json::from_str(
        r#"{ "audio_output": { "device": { "id": "coreaudio:abc", "name": "DAC" } } }"#,
    )
    .unwrap();
    let device = settings.audio_output.device.as_ref().unwrap();
    assert_eq!(
        (device.id.as_str(), device.name.as_str()),
        ("coreaudio:abc", "DAC")
    );
    assert!(settings.audio_output.wait_for_device);
}
