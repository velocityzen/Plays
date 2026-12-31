use std::path::PathBuf;

use gpui::TestAppContext;
use parking_lot::Mutex;
use peers::fake::{Fake, paired_with};
use stream_server::{Served, Source};

use super::*;
use crate::cast::link::{Ends, Link, Phase, Request, STATUS_POLL};
use crate::cast::spawner::Spawner;
use crate::cast::target::Shows;
use crate::cast::tests::{get_proven, server_of};
use crate::files::Folder;
use crate::resources::Resources;
use crate::testing::{fixture, wait_until};
use media::Orientation;
use media::Tags;
use media::framing::{ASPECT_RATIOS, Adjustments, CROPS};
use media::hdr::ColorFormat;
use media::testing::http;

/// A Plays whose hardware decodes `codecs`, its screen showing `hdr`.
fn able(codecs: &[Codec], hdr: &[peers::Hdr]) -> Capabilities {
    Capabilities {
        decodes: codecs.iter().copied().collect(),
        hdr: hdr.iter().copied().collect(),
        screen: Some((3840, 2160)),
        channels: Some(2),
    }
}

/// Pairings kept while the test runs.
fn pairings() -> Arc<PlaysPairings> {
    Arc::new(PlaysPairings::load(&Folder::default(), None))
}

/// `fake` as a target finds it, called Den, paired with as `pairings` say.
fn found(
    fake: &Fake,
    capabilities: Capabilities,
    pairings: &Arc<PlaysPairings>,
) -> (PlaysTarget, Device) {
    let target = PlaysTarget::with(vec![fake.peer("Den", capabilities)], Arc::clone(pairings));
    let device = target.devices().remove(0);
    (target, device)
}

/// `fake` paired with, as `pairings` keep it.
fn paired(fake: &Fake, pairings: &PlaysPairings) {
    let paired = paired_with(fake);
    pairings.keep(fake.receiver().id(), "Den", &paired);
}

#[test]
fn another_plays_is_found_as_a_device_that_shows_video() {
    let fake = Fake::start();
    let (target, device) = found(&fake, Capabilities::default(), &pairings());
    assert_eq!(target.kind(), Protocol::Plays);
    assert_eq!(device.kind, Protocol::Plays);
    assert_eq!(device.id, fake.receiver().id());
    assert_eq!(device.name, "Den");
    assert_eq!(device.shows, Shows::Video);
    assert_eq!(device.address, fake.addresses()[0]);
    let gone = Device {
        id: "0".repeat(16),
        ..device
    };
    assert!(matches!(target.connect(&gone).map(drop), Err(Error::Gone)));
}

#[test]
fn pairing_with_the_pin_it_shows_lets_it_be_cast_to() {
    let fake = Fake::start();
    let pairings = pairings();
    let (target, device) = found(&fake, Capabilities::default(), &pairings);
    assert!(matches!(
        target.connect(&device).map(drop),
        Err(Error::NeedsPin)
    ));
    assert!(fake.played().pin.is_none(), "shown before pairing");

    let pairing = target.pair(&device).unwrap();
    let pin = fake.pin();
    assert_eq!(
        fake.played().asked_by,
        Some(computer::name()),
        "asked by this computer's name"
    );
    pairing.finish(&pin).unwrap();
    assert_eq!(
        pairings.receivers(),
        [(device.id.clone(), "Den".to_owned())]
    );
    let mut session = target.connect(&device).unwrap();
    assert!(session.profile().is_player);
    session.play().unwrap();
    fake.wait_until(|played| played.senders.len() == 1);
    assert_eq!(fake.played().senders, [computer::name()]);
}

#[test]
fn a_wrong_pin_fails_and_the_next_try_shows_another() {
    let fake = Fake::start();
    let pairings = pairings();
    let (target, device) = found(&fake, Capabilities::default(), &pairings);
    let pairing = target.pair(&device).unwrap();
    let shown = fake.pin();
    let wrong = if shown == "0000" { "1111" } else { "0000" };
    assert!(matches!(pairing.finish(wrong), Err(Error::Failed(_))));
    fake.wait_until(|played| played.pin.is_none());
    assert!(pairings.receivers().is_empty());
    assert!(matches!(
        target.connect(&device).map(drop),
        Err(Error::NeedsPin)
    ));

    let pairing = target.pair(&device).unwrap();
    pairing.finish(&fake.pin()).unwrap();
    assert!(target.connect(&device).is_ok());
}

#[test]
fn a_plays_that_forgot_this_computer_asks_for_a_pin_again() {
    let fake = Fake::start();
    let pairings = pairings();
    let (target, device) = found(&fake, Capabilities::default(), &pairings);
    paired(&fake, &pairings);
    drop(target.connect(&device).unwrap());
    let controller = fake.played().paired[0].id.clone();
    fake.receiver().forget(&controller);

    assert!(matches!(
        target.connect(&device).map(drop),
        Err(Error::NeedsPin)
    ));
    assert!(pairings.receivers().is_empty(), "kept what it forgot");
    let pairing = target.pair(&device).unwrap();
    pairing.finish(&fake.pin()).unwrap();
    assert!(target.connect(&device).is_ok());
}

/// Pairings kept while the test runs, told and let go of at once.
fn pairings_here() -> Arc<PlaysPairings> {
    Arc::new(PlaysPairings::load(&Folder::default(), None).deleting_by(Spawner::Here))
}

/// `pairings` as the app's, and `targets` what it casts with.
fn app_with(cx: &mut TestAppContext, pairings: &Arc<PlaysPairings>, targets: Vec<Arc<dyn Target>>) {
    cx.update(|cx| {
        cx.set_global(Casting::local(targets));
        cx.set_global(AppPlaysPairings(Arc::clone(pairings)));
    });
}

#[gpui::test]
fn a_plays_forgotten_here_is_asked_to_forget_this_one_too(cx: &mut TestAppContext) {
    let fake = Fake::start();
    let pairings = pairings_here();
    let (target, device) = found(&fake, Capabilities::default(), &pairings);
    paired(&fake, &pairings);
    let this = fake.played().paired[0].id.clone();
    let target = Arc::new(target);
    app_with(cx, &pairings, vec![target.clone()]);

    cx.update(|cx| forget(&device.id, cx));
    assert!(pairings.receivers().is_empty());
    // Told at once, as here it's told on this thread.
    assert!(fake.paired().is_empty());
    let played = fake.wait_until(|played| !played.forgotten.is_empty());
    assert_eq!(played.forgotten, [this]);
    drop(played);
    assert!(matches!(
        target.connect(&device).map(drop),
        Err(Error::NeedsPin)
    ));
}

/// Not found, or gone, the other Plays isn't told, and it's forgotten
/// here all the same.
#[gpui::test]
fn a_plays_forgotten_here_is_forgotten_whether_or_not_it_hears(cx: &mut TestAppContext) {
    let unfound = Fake::start();
    let gone = Fake::start();
    let pairings = pairings_here();
    paired(&unfound, &pairings);
    let (target, device) = found(&gone, Capabilities::default(), &pairings);
    pairings.keep(gone.receiver().id(), "Studio", &paired_with(&gone));
    app_with(cx, &pairings, vec![Arc::new(target)]);
    drop(gone);

    cx.update(|cx| forget(unfound.receiver().id(), cx));
    cx.update(|cx| forget(&device.id, cx));
    assert!(pairings.receivers().is_empty());
    assert!(unfound.played().forgotten.is_empty(), "told, not found");
    assert_eq!(unfound.paired().len(), 1);
}

#[gpui::test]
fn a_plays_that_forgets_this_one_as_it_casts_there_ends_the_cast(cx: &mut TestAppContext) {
    let fake = Fake::start();
    let (link, _served) = casting(
        cx,
        &fake,
        able(&[Codec::H264], &[]),
        request(Source::File(fixture("clip.mp4"))),
    );
    fake.wait_until(|played| played.loaded.is_some());
    let this = fake.played().paired[0].id.clone();
    assert!(fake.receiver().forget(&this));
    wait_until(cx, |cx| {
        cx.executor().advance_clock(STATUS_POLL);
        cx.run_until_parked();
        !matches!(link.phase(), Phase::On { .. })
    });
    assert_eq!(link.phase(), Phase::Over(Error::Forgotten));
}

/// Another Plays answering at the address of one paired with, by its id,
/// isn't that Plays, as it can't sign with its key: the cast fails, and
/// the pairing is kept for when that Plays answers again.
#[test]
fn another_plays_answering_for_one_paired_with_leaves_its_pairing_kept() {
    let fake = Fake::start();
    let other = Fake::start();
    let pairings = pairings();
    paired(&fake, &pairings);
    let in_its_place = Peer {
        addresses: other.addresses(),
        ..fake.peer("Den", Capabilities::default())
    };
    let target = PlaysTarget::with(vec![in_its_place], Arc::clone(&pairings));
    let device = target.devices().remove(0);

    assert!(matches!(
        target.connect(&device).map(drop),
        Err(Error::Failed(_))
    ));
    assert_eq!(
        pairings.receivers(),
        [(fake.receiver().id().to_owned(), "Den".to_owned())],
        "kept"
    );
    let (target, device) = found(&fake, Capabilities::default(), &pairings);
    assert!(target.connect(&device).is_ok());
}

/// Another Plays, answering at the address of one found, pairs with the
/// PIN it shows, but by a key that isn't that one's: nothing is kept.
#[test]
fn a_pairing_with_another_plays_in_the_place_of_one_found_is_not_kept() {
    let fake = Fake::start();
    let other = Fake::start();
    let pairings = pairings();
    let in_its_place = Peer {
        addresses: other.addresses(),
        ..fake.peer("Den", Capabilities::default())
    };
    let target = PlaysTarget::with(vec![in_its_place], Arc::clone(&pairings));
    let device = target.devices().remove(0);

    let pairing = target.pair(&device).unwrap();
    assert!(matches!(
        pairing.finish(&other.pin()),
        Err(Error::Failed(_))
    ));
    assert!(pairings.receivers().is_empty(), "kept");
}

#[test]
fn a_plays_that_stopped_answering_is_gone() {
    let fake = Fake::start();
    let pairings = pairings();
    let (target, device) = found(&fake, Capabilities::default(), &pairings);
    paired(&fake, &pairings);
    drop(fake);
    assert!(matches!(
        target.connect(&device).map(drop),
        Err(Error::Gone)
    ));
    assert!(matches!(target.pair(&device).map(drop), Err(Error::Gone)));
}

#[test]
fn what_another_plays_can_do_is_its_profile_and_is_shown() {
    let fake = Fake::start();
    let decodes = [Codec::Hevc, Codec::ProRes422, Codec::ProResHq];
    let able = able(&decodes, &[peers::Hdr::Pq]);
    let (target, device) = found(&fake, able.clone(), &pairings());
    assert_eq!(target.capabilities(&device), Some(able.clone()));
    let profile = profile(&able);
    assert!(profile.is_player);
    let kinds = [ProRes::Standard, ProRes::Hq].map(VideoCodec::ProRes);
    assert_eq!(profile.video, [&[VideoCodec::Hevc][..], &kinds].concat());
    assert_eq!(profile.hdr, [Hdr::Hdr10]);

    assert_eq!(
        describe(&able),
        "HEVC, ProRes 422/HQ · PQ · 3840×2160 · 2 channels"
    );
    let all = Capabilities {
        decodes: Codec::ALL.into(),
        ..Capabilities::default()
    };
    assert_eq!(
        describe(&all),
        "H.264, HEVC, VP9, AV1, ProRes Proxy/LT/422/HQ/4444/XQ"
    );
    let bare = Capabilities::default();
    assert_eq!(describe(&bare), "no hardware decoding");
    let mono = Capabilities {
        channels: Some(1),
        ..Capabilities::default()
    };
    assert_eq!(describe(&mono), "no hardware decoding · 1 channel");
    assert_eq!(
        to_json(&able),
        serde_json::json!({
            "decodes": ["HEVC", "ProRes 422", "ProRes 422 HQ"],
            "hdr": ["PQ"],
            "screen": [3840, 2160],
            "channels": 2,
        })
    );
    assert_eq!(
        to_json(&bare),
        serde_json::json!({"decodes": [], "hdr": [], "screen": null, "channels": null})
    );
}

/// The clip, or `source`, to cast from where the block is.
fn request(source: Source) -> Request {
    Request {
        source,
        tags: Tags {
            artist: Some("Someone".into()),
            album: Some("Clips".into()),
            album_artist: Some("Many".into()),
            ..Tags::titled("Clip")
        },
        cover: Some(Arc::from(&b"\x89PNG\r\n\x1a\n and so on"[..])),
        video: Pick::Best,
        audio: Pick::Stream(1),
        subtitles: None,
        start: 0.5,
        autoplay: true,
        volume: 0.5,
        muted: false,
        looping: false,
        speed: 1.0,
        picture_here: false,
        changes: Changes::default(),
        cast_id: "a block".into(),
        resources: Resources::default(),
    }
}

/// `request` cast to `fake`, paired with, which decodes `codecs`, through
/// a link on the test's executor, once it plays there.
fn casting(
    cx: &mut TestAppContext,
    fake: &Fake,
    capabilities: Capabilities,
    request: Request,
) -> (Link, Arc<Mutex<Served>>) {
    let pairings = pairings();
    let (target, device) = found(fake, capabilities, &pairings);
    paired(fake, &pairings);
    let served = Arc::default();
    let link = Link::start(
        Arc::new(target),
        device,
        server_of(&served),
        request,
        &mut Ends::default(),
        &cx.executor(),
    );
    wait_until(cx, |_| link.phase() != Phase::Connecting);
    assert!(
        matches!(link.phase(), Phase::On { .. }),
        "{:?}",
        link.phase()
    );
    (link, served)
}

#[gpui::test]
fn a_file_goes_to_another_plays_as_it_is_with_how_to_play_it(cx: &mut TestAppContext) {
    let fake = Fake::start();
    let (link, served) = casting(
        cx,
        &fake,
        able(&[Codec::H264], &[]),
        request(Source::File(fixture("clip.mp4"))),
    );
    let played = fake.wait_until(|played| played.loaded.is_some());
    let loaded = played.loaded.clone().unwrap();
    drop(played);
    let cast = served.lock().casts().remove(0);
    assert_eq!(cast.plan().delivery, stream_server::Delivery::File);
    assert_eq!(loaded.url, cast.url());
    assert_eq!(
        (loaded.title.as_str(), loaded.start, loaded.volume),
        ("Clip", 0.5, 0.5)
    );
    assert_eq!(
        [&loaded.artist, &loaded.album, &loaded.album_artist].map(Option::as_deref),
        [Some("Someone"), Some("Clips"), Some("Many")]
    );
    let cover = loaded.cover.expect("the cover it shows");
    assert!(cover.url.ends_with("/beside1.png"), "{cover:?}");
    let picture = get_proven(&cover.url, cover.certificate.as_deref());
    assert!(picture.ends_with(b"and so on"));
    let clip = get_proven(&loaded.url, loaded.certificate.as_deref());
    assert_eq!(clip, std::fs::read(fixture("clip.mp4")).unwrap());
    assert_eq!(
        (loaded.video, loaded.audio),
        (peers::Pick::Default, peers::Pick::Stream(1))
    );
    assert_eq!(loaded.changes, changes(&Changes::default()));
    assert_eq!(
        (
            loaded.changes.tone_curve.as_str(),
            loaded.changes.deblock.as_str(),
            loaded.changes.deband.as_str()
        ),
        ("bt2390", "off", "off"),
        "the block's own"
    );
    assert!(matches!(link.phase(), Phase::On { serves, .. } if serves == "as is"));
}

/// Another Plays has its own limiter, so it's told of a volume above full.
#[gpui::test]
fn another_plays_goes_above_full_volume_itself(cx: &mut TestAppContext) {
    let fake = Fake::start();
    let loud = Request {
        volume: 1.5,
        ..request(Source::File(fixture("clip.mp4")))
    };
    let (mut link, _served) = casting(cx, &fake, able(&[Codec::H264], &[]), loud);
    let played = fake.wait_until(|played| played.loaded.is_some());
    assert_eq!(played.loaded.as_ref().unwrap().volume, 1.5);
    drop(played);
    link.set_volume(2.0, false);
    cx.run_until_parked();
    let louder = peers::Command::Volume {
        volume: 2.0,
        muted: false,
    };
    fake.wait_until(|played| played.commands.contains(&louder));
}

#[gpui::test]
fn a_stream_goes_to_another_plays_by_its_own_url(cx: &mut TestAppContext) {
    let fake = Fake::start();
    let at = http::serve(fixture("clip.mp4").parent().unwrap().to_owned(), None);
    let url = format!("http://{at}/clip.mp4");
    let stream = Source::Stream {
        url: url.clone(),
        certificate: None,
        live: false,
    };
    let (_link, served) = casting(cx, &fake, able(&[Codec::H264], &[]), request(stream));
    let played = fake.wait_until(|played| played.loaded.is_some());
    let loaded = played.loaded.as_ref().unwrap();
    assert_eq!((&loaded.url, &loaded.certificate), (&url, &None));
    assert_eq!(
        served.lock().casts()[0].plan().delivery,
        stream_server::Delivery::Direct
    );
}

/// A stream that another Plays casts here goes on to a third one through the
/// stream server here, with its certificate. The first answers only this
/// computer.
#[gpui::test]
fn a_stream_that_another_plays_casts_here_goes_on_to_a_third(cx: &mut TestAppContext) {
    let casts = Arc::default();
    let mut sender = server_of(&casts);
    let clip = Source::File(fixture("clip.mp4"));
    let received = sender
        .add(
            stream_server::CastRequest::new(clip, Profile::player()),
            ([127, 0, 0, 1], 0).into(),
        )
        .unwrap();
    let url = received.url();
    let certificate = received.certificate_of(&url).map(str::to_owned);
    assert!(certificate.is_some());
    let stream = Source::Stream {
        url: url.clone(),
        certificate: certificate.clone(),
        live: false,
    };
    let fake = Fake::start();
    let (_link, served) = casting(cx, &fake, able(&[Codec::H264], &[]), request(stream));
    let played = fake.wait_until(|played| played.loaded.is_some());
    let loaded = played.loaded.clone().unwrap();
    drop(played);
    let cast = served.lock().casts().remove(0);
    assert_eq!(cast.plan().delivery, stream_server::Delivery::File);
    assert_eq!(loaded.url, cast.url());
    assert_ne!(loaded.url, url);
    assert_ne!(loaded.certificate, certificate);
    let clip = get_proven(&loaded.url, loaded.certificate.as_deref());
    assert_eq!(clip, std::fs::read(fixture("clip.mp4")).unwrap());
}

#[gpui::test]
fn a_stream_at_another_scheme_goes_to_another_plays_by_its_own_url(cx: &mut TestAppContext) {
    let fake = Fake::start();
    let at = media::testing::tcp::serve(fixture("clip-chapters.mkv"));
    let url = format!("tcp://{at}");
    let stream = Source::Stream {
        url: url.clone(),
        certificate: None,
        live: false,
    };
    let (_link, served) = casting(cx, &fake, able(&[Codec::H264], &[]), request(stream));
    let played = fake.wait_until(|played| played.loaded.is_some());
    let loaded = played.loaded.as_ref().unwrap();
    assert_eq!((&loaded.url, &loaded.certificate), (&url, &None));
    assert_eq!(
        served.lock().casts()[0].plan().delivery,
        stream_server::Delivery::Direct
    );
}

#[gpui::test]
fn other_tracks_subtitles_and_changes_are_told_and_nothing_is_served_again(
    cx: &mut TestAppContext,
) {
    let fake = Fake::start();
    let (mut link, served) = casting(
        cx,
        &fake,
        able(&[Codec::H264], &[]),
        request(Source::File(fixture("clip-subs.mkv"))),
    );
    let first = served.lock().casts().remove(0).url();
    fake.wait_until(|played| played.loaded.is_some());

    link.reload(Pick::Stream(0), Pick::Stream(1), None);
    let delayed = Changes {
        audio_delay: 0.25,
        subtitle_delay: -1.0,
        picture: Adjustments {
            orientation: Orientation::new(1, true),
            aspect: None,
            crop: Some(CROPS[5]),
            projection: None,
            colors: None,
        },
        ..Changes::default()
    };
    link.set_changes(delayed);
    link.set_subtitles(Some(crate::cast::SubtitleChoice {
        source: stream_server::SubtitleSource::Track(2),
        language: None,
        name: "Track 1".into(),
        style: Default::default(),
        text: None,
    }));
    cx.run_until_parked();
    let played = fake.wait_until(|played| played.commands.len() >= 4);
    let told: Vec<&peers::Command> = played.commands.iter().skip(1).collect();
    assert!(
        matches!(
            told[..],
            [
                peers::Command::Tracks {
                    video: peers::Pick::Stream(0),
                    audio: peers::Pick::Stream(1)
                },
                peers::Command::Changes(changes),
                peers::Command::Subtitles {
                    subtitles: Some(peers::Subtitles::Stream { index: 2, forced: false })
                },
            ] if changes.audio_delay == 0.25
                && changes.turns == 1
                && changes.crop == Some(f64::from(CROPS[5].value))
        ),
        "{told:?}"
    );
    drop(played);
    let casts = served.lock().casts();
    assert_eq!(casts.len(), 1);
    assert_eq!(casts[0].url(), first, "served again");

    // As it is already: nothing told.
    link.set_changes(delayed);
    cx.run_until_parked();
    assert_eq!(fake.played().commands.len(), 4);
}

#[gpui::test]
fn a_subtitle_file_beside_the_video_is_served_and_its_url_given(cx: &mut TestAppContext) {
    let fake = Fake::start();
    let srt = fixture("clip.srt");
    let request = Request {
        subtitles: Some(crate::cast::SubtitleChoice {
            source: stream_server::SubtitleSource::File {
                path: srt.clone(),
                stream: 0,
                encoding: None,
                class: None,
            },
            language: None,
            name: "clip.srt".into(),
            style: Default::default(),
            text: None,
        }),
        ..request(Source::File(fixture("clip.mp4")))
    };
    let (_link, _served) = casting(cx, &fake, able(&[Codec::H264], &[]), request);
    let played = fake.wait_until(|played| played.loaded.is_some());
    let Some(peers::Subtitles::File {
        url,
        certificate,
        stream: 0,
        forced: false,
        class: None,
    }) = played.loaded.as_ref().unwrap().subtitles.clone()
    else {
        panic!("{:?}", played.loaded);
    };
    drop(played);
    let body = get_proven(&url, certificate.as_deref());
    assert_eq!(body, std::fs::read(srt).unwrap());
}

/// How the file at `path` goes to another Plays that can do as `able`
/// says.
fn serves(cx: &mut TestAppContext, able: Capabilities, path: PathBuf) -> String {
    let fake = Fake::start();
    let request = Request {
        audio: Pick::Best,
        ..request(Source::File(path))
    };
    let (link, _) = casting(cx, &fake, able, request);
    match link.phase() {
        Phase::On { serves, .. } => serves,
        phase => panic!("{phase:?}"),
    }
}

#[gpui::test]
fn it_says_what_another_plays_does_in_software(cx: &mut TestAppContext) {
    // H.264, in SDR.
    let clip = || fixture("clip.mp4");
    assert_eq!(serves(cx, able(&[Codec::H264], &[]), clip()), "as is");
    assert_eq!(
        serves(cx, able(&[Codec::Hevc, Codec::Av1], &[]), clip()),
        "as is, decoded in software there"
    );
    // FFV1, which no hardware decodes, in PQ.
    let every = Codec::ALL;
    let hdr10 = || fixture("clip-hdr10.mkv");
    assert_eq!(
        serves(cx, able(&every, &[peers::Hdr::Pq]), hdr10()),
        "as is, decoded in software there"
    );
    let sdr = "as is, decoded in software there, fitted to SDR there";
    assert_eq!(serves(cx, able(&every, &[]), hdr10()), sdr);
    assert_eq!(serves(cx, able(&every, &[peers::Hdr::Hlg]), hdr10()), sdr);
}

/// ProRes is decoded in software there unless the other Plays decodes
/// the file's own kind: a GPU decoding 422 and HQ may not decode LT.
#[gpui::test]
fn it_says_another_plays_decodes_prores_in_software_but_of_kinds_it_says(cx: &mut TestAppContext) {
    let Some(lt) = crate::testing::ignored("prores/Sequence_1-Apple_ProRes_422_LT.mov") else {
        return;
    };
    let others = able(&[Codec::ProRes422, Codec::ProResHq, Codec::ProRes4444], &[]);
    assert_eq!(
        serves(cx, others, lt.clone()),
        "as is, decoded in software there"
    );
    assert_eq!(serves(cx, able(&[Codec::ProResLt], &[]), lt), "as is");
}

#[test]
fn a_track_too_far_to_tell_is_the_default() {
    assert_eq!(pick(Pick::Stream(usize::MAX)), peers::Pick::Default);
    assert_eq!(pick(Pick::Stream(3)), peers::Pick::Stream(3));
    assert_eq!(pick(Pick::Best), peers::Pick::Default);
    assert_eq!(pick(Pick::Off), peers::Pick::Off);
}

#[test]
fn what_the_block_does_is_what_another_plays_is_told_but_its_gamma() {
    let effects = media::Effects {
        dialogue_boost: true,
        skip_silence: true,
        ..Default::default()
    };
    let block = Changes {
        audio_delay: -0.5,
        subtitle_delay: 2.0,
        subtitle_speed: 1.25,
        // As the stream server's: after the media's own turns, with the
        // gamma.
        adjustments: Some(stream_server::Adjustments {
            turns: 2,
            mirrored: false,
            aspect: Some(4.0 / 3.0),
            crop: None,
            gamma: 0.8,
            colors: Some(ColorFormat::HdrP3),
        }),
        // The viewer's own.
        picture: Adjustments {
            orientation: Orientation::new(3, true),
            aspect: Some(ASPECT_RATIOS[1]),
            crop: None,
            projection: None,
            colors: Some(ColorFormat::HdrP3),
        },
        tone: media::hdr::ToneMapping {
            own: false,
            curve: media::hdr::ToneCurve::DolbyStatic203,
        },
        filters: filters::Filters {
            deinterlace: true,
            deblock: filters::Deblock::Strong,
            deband: filters::Deband::Light,
        },
        effects,
        loudness: Some(media::loudness::Measured {
            track: 3,
            loudness: -20.5,
        }),
    };
    let told = changes(&block);
    assert_eq!(
        told,
        peers::Changes {
            audio_delay: -0.5,
            subtitle_delay: 2.0,
            subtitle_speed: 1.25,
            turns: 3,
            mirrored: true,
            aspect: Some(f64::from(ASPECT_RATIOS[1].value)),
            crop: None,
            colors: "hdr-p3".into(),
            own_curves: false,
            tone_curve: "dolby-static-203".into(),
            deinterlace: true,
            deblock: "strong".into(),
            deband: "light".into(),
            effects,
            loudness: Some(peers::Loudness {
                stream: 3,
                lufs: -20.5,
            }),
        }
    );
    let taken = |told: peers::Changes| {
        let command = peers::Command::Changes(told);
        assert_eq!(command.clone().checked(), Ok(command));
    };
    taken(told);
    taken(changes(&Changes::default()));
}

#[test]
fn subtitles_are_told_as_another_plays_finds_them() {
    assert_eq!(
        subtitles(&PlayedSubtitles::Captions {
            video: 0,
            kind: Kind::Cea708
        }),
        peers::Subtitles::Captions {
            video: 0,
            cea708: true
        }
    );
    assert_eq!(
        subtitles(&PlayedSubtitles::Stream {
            index: 4,
            forced: true
        }),
        peers::Subtitles::Stream {
            index: 4,
            forced: true
        }
    );
}

/// Another Plays is loaded at the block's speed, told each other speed
/// and each frame to step through, and moves on at the speed it says it
/// plays at.
#[gpui::test]
fn another_plays_is_told_its_speed_and_each_frame_step(cx: &mut TestAppContext) {
    let fake = Fake::start();
    let request = Request {
        speed: 1.5,
        ..request(Source::File(fixture("clip.mp4")))
    };
    let (mut link, _served) = casting(cx, &fake, able(&[Codec::H264], &[]), request);
    let played = fake.wait_until(|played| played.loaded.is_some());
    assert_eq!(played.loaded.as_ref().map(|load| load.speed), Some(1.5));
    drop(played);

    link.set_speed(2.0);
    link.step(false);
    cx.run_until_parked();
    let played = fake.wait_until(|played| played.commands.len() >= 3);
    assert_eq!(
        played.commands[1..],
        [
            peers::Command::Speed { speed: 2.0 },
            peers::Command::Step { forward: false }
        ]
    );
    drop(played);
    // As it plays already: nothing told.
    link.set_speed(2.0);
    cx.run_until_parked();
    assert_eq!(fake.played().commands.len(), 3);

    fake.play_to(peers::State::Playing, 1.0);
    cx.executor().advance_clock(STATUS_POLL);
    cx.run_until_parked();
    fake.play_to(peers::State::Playing, 1.25);
    cx.executor().advance_clock(STATUS_POLL);
    cx.run_until_parked();
    assert_eq!(link.position(), 1.25);
    cx.executor().advance_clock(STATUS_POLL / 4);
    cx.run_until_parked();
    assert_eq!(link.position(), 1.5, "moved on at twice its speed");
}
