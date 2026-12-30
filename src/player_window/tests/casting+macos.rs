use super::*;

/// Turned here, the picture is turned there: re-encoded, served again
/// from where it was.
#[gpui::test]
fn adjusting_the_picture_has_the_video_re_encoded_to_show_it(cx: &mut TestAppContext) {
    let (window, mut cx, fake, tv) = start(cx, "clip.mp4", false);
    let view = block(window, &cx);
    let first = cast(window, &mut cx, &fake, &tv);
    assert_eq!(first.segments, None, "the file as it is");

    view.update(&mut cx, |view, cx| view.rotate(1, cx));
    wait(&mut cx, "it to load again", |_| {
        loads(&fake, &tv).len() == 2
    });
    let turned = loads(&fake, &tv).remove(1);
    assert!(turned.segments.is_some(), "re-encoded into HLS");
    wait(&mut cx, "the block to say it goes", |cx| {
        stays_here(window, cx).is_empty()
    });

    // Back as the file is, it goes as it is again.
    view.update(&mut cx, |view, cx| view.reset_picture(cx));
    wait(&mut cx, "it to load again", |_| {
        loads(&fake, &tv).len() == 3
    });
    assert_eq!(loads(&fake, &tv).remove(2).segments, None);

    // Another gamma for its kind of video re-encodes it too. The window
    // takes it as its own first, so the gamma every test's picture is
    // drawn with stays as it is.
    window
        .update(&mut cx, |player_window, _, _| {
            player_window.take_gamma_as_applied([1.5, 1.0])
        })
        .unwrap();
    cx.update(|_, cx| cx.global_mut::<Settings>().sdr_gamma = 1.5);
    view.update(&mut cx, |view, cx| view.picture_settings_changed(cx));
    wait(&mut cx, "it to load again", |_| {
        loads(&fake, &tv).len() == 4
    });
    assert!(loads(&fake, &tv).remove(3).segments.is_some());
}

/// Video re-encoded for something else is deblocked and debanded there as it
/// is here, served again as that changes, the block saying nothing stays;
/// progressive video deinterlaced is served as it was.
#[gpui::test]
fn deblocking_and_debanding_go_with_video_re_encoded_for_something_else(cx: &mut TestAppContext) {
    use crate::settings::{Debanding, Deblocking};

    let (window, mut cx, fake, tv) = start(cx, "clip.mp4", false);
    let view = block(window, &cx);
    cast(window, &mut cx, &fake, &tv);
    view.update(&mut cx, |view, cx| view.rotate(1, cx));
    wait(&mut cx, "it to load again", |_| {
        loads(&fake, &tv).len() == 2
    });

    view.update(&mut cx, |view, cx| {
        view.set_deblocking(Deblocking::Strong, cx)
    });
    wait(&mut cx, "it to load again", |_| {
        loads(&fake, &tv).len() == 3
    });
    let deblocked = loads(&fake, &tv).remove(2);
    assert!(deblocked.segments.is_some(), "re-encoded into HLS");
    assert!(stays_here(window, &mut cx).is_empty());
    view.update(&mut cx, |view, cx| view.turn_deinterlace(|_| true, cx));
    // The link does what it's sent as the test runs what's ready.
    cx.run_until_parked();
    assert_eq!(loads(&fake, &tv).len(), 3, "nothing to deinterlace");

    view.update(&mut cx, |view, cx| {
        view.set_debanding(Debanding::Strong, cx)
    });
    wait(&mut cx, "it to load again", |_| {
        loads(&fake, &tv).len() == 4
    });
    assert!(stays_here(window, &mut cx).is_empty());
    view.update(&mut cx, |view, cx| view.set_deblocking(Deblocking::Off, cx));
    wait(&mut cx, "it to load again", |_| {
        loads(&fake, &tv).len() == 5
    });
}

#[gpui::test]
fn bitmap_subtitles_have_the_video_re_encoded_to_be_drawn_in(cx: &mut TestAppContext) {
    let (window, mut cx, fake, tv) = start(cx, "clip-dvdsub.mkv", false);
    let view = block(window, &cx);
    view.update(&mut cx, |view, cx| {
        view.select_track(TrackKind::Subtitle, None, cx)
    });
    let first = cast(window, &mut cx, &fake, &tv);
    assert!(first.start < 0.01);
    say(&fake, &tv, State::Paused, 1.25);
    wait(&mut cx, "the bar to follow the TV", |cx| {
        view.read_with(cx, |view, _| (view.position() - 1.25).abs() < 1e-9)
    });

    // Picked, they go drawn in: served again, at a URL of its own.
    view.update(&mut cx, |view, cx| {
        view.select_track(TrackKind::Subtitle, Some(2), cx)
    });
    wait(&mut cx, "it to load again", |_| {
        loads(&fake, &tv).len() == 2
    });
    let drawn = loads(&fake, &tv).remove(1);
    assert_ne!(drawn.url, first.url);
    assert_eq!(drawn.subtitles, None, "nothing for the TV to show itself");
    assert!((drawn.start - 1.25).abs() < 0.01, "from where it was");
    assert_eq!(get(&first.url).0, 404, "the first is no longer served");
    assert_eq!(get(&drawn.url).0, 200);
    wait(&mut cx, "the block to say they go", |cx| {
        !stays_here(window, cx).contains(&BITMAPS_STAY)
    });

    // Their forced events alone, drawn in again.
    view.update(&mut cx, |view, cx| view.turn_forced(|_| true, cx));
    wait(&mut cx, "it to load again", |_| {
        loads(&fake, &tv).len() == 3
    });
    let forced = loads(&fake, &tv).remove(2);
    assert_ne!(forced.url, drawn.url);
    assert_eq!(forced.subtitles, None);

    // Turned off, it is served again without them.
    view.update(&mut cx, |view, cx| {
        view.select_track(TrackKind::Subtitle, None, cx)
    });
    wait(&mut cx, "it to load again", |_| {
        loads(&fake, &tv).len() == 4
    });
    let plain = loads(&fake, &tv).remove(3);
    assert_ne!(plain.url, forced.url);
    assert_eq!(get(&forced.url).0, 404);
}
