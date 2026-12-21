use std::sync::mpsc;

use super::*;

const ID: &str = "02:00:00:00:00:02";

/// The best format there is, PCM, 24-bit stereo at 48 kHz.
fn best() -> Format {
    Format::ALL[0]
}

#[test]
fn a_format_played_is_kept_in_the_folder_and_read_back() {
    let folder = Folder::for_test("airplay-sound");
    let formats = SpeakerFormats::load(&folder);
    assert_eq!(formats.start_for(ID), None, "none kept yet");
    formats.played(ID, Format::ALAC);
    assert_eq!(formats.start_for(ID), Some(Format::ALAC));

    let path = folder.file(FILE).unwrap();
    let kept: BTreeMap<String, String> =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(kept, [(ID.to_owned(), "ALAC/44100/16/2".to_owned())].into());
    let again = SpeakerFormats::load(&folder);
    assert_eq!(again.start_for(ID), Some(Format::ALAC));
    assert_eq!(again.start_for("another"), None);
}

/// Lost before it settled, it starts a format down; lost in the last one,
/// from its best again.
#[test]
fn a_format_lost_in_is_stepped_down_from_and_the_last_forgotten() {
    let folder = Folder::for_test("airplay-sound-lost");
    let formats = SpeakerFormats::load(&folder);
    formats.lost(ID, best());
    assert_eq!(formats.start_for(ID), Some(Format::ALL[1]));
    formats.lost(ID, Format::ALAC);
    assert_eq!(formats.start_for(ID), Some(Format::PCM));
    let last = *Format::ALL.last().unwrap();
    formats.lost(ID, last);
    assert_eq!(formats.start_for(ID), None);
    assert_eq!(SpeakerFormats::load(&folder).start_for(ID), None);
}

/// A file it can't read is left out, and saved over once there's one to
/// keep; a format it no longer sends is no start.
#[test]
fn a_broken_file_or_a_format_not_sent_is_no_start() {
    let folder = Folder::for_test("airplay-sound-broken");
    let path = folder.file(FILE).unwrap();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "{ not json").unwrap();
    let formats = SpeakerFormats::load(&folder);
    assert_eq!(formats.start_for(ID), None);
    formats.played(ID, Format::PCM);
    assert_eq!(
        SpeakerFormats::load(&folder).start_for(ID),
        Some(Format::PCM)
    );

    fs::write(&path, r#"{ "02:00:00:00:00:02": "AAC/44100/16/2" }"#).unwrap();
    assert_eq!(SpeakerFormats::load(&folder).start_for(ID), None);
}

#[test]
fn without_a_folder_they_are_kept_while_the_app_runs() {
    let formats = SpeakerFormats::load(&Folder::default());
    formats.played(ID, best());
    assert_eq!(formats.start_for(ID), Some(best()));
}

/// Settled, the format's kept and the app isn't told; lost after, it stays
/// kept; lost before, it's stepped down from. The app hears it lost, and
/// the default followed, either way.
#[test]
fn a_speaker_keeps_what_settled_and_steps_down_from_what_was_lost_first() {
    let formats = Arc::new(SpeakerFormats::load(&Folder::default()));
    let (told, heard) = mpsc::channel();
    let on_event = keeping(formats.clone(), ID.into(), best(), move |event| {
        told.send(event).unwrap();
    });
    on_event(DeviceEvent::Settled);
    assert_eq!(formats.start_for(ID), Some(best()));
    on_event(DeviceEvent::Lost);
    assert_eq!(formats.start_for(ID), Some(best()), "it had settled");
    on_event(DeviceEvent::Followed);
    assert_eq!(
        heard.try_iter().collect::<Vec<_>>(),
        [DeviceEvent::Lost, DeviceEvent::Followed]
    );

    let (told, heard) = mpsc::channel();
    let on_event = keeping(formats.clone(), ID.into(), best(), move |event| {
        told.send(event).unwrap();
    });
    on_event(DeviceEvent::Lost);
    assert_eq!(formats.start_for(ID), Some(Format::ALL[1]));
    assert_eq!(heard.try_iter().collect::<Vec<_>>(), [DeviceEvent::Lost]);
}
