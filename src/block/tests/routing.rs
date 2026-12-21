use gpui::TestAppContext;

use super::*;
use crate::audio::AudioEngine;
use crate::settings::Settings;

fn device(id: &str) -> AudioDevice {
    AudioDevice {
        id: id.into(),
        name: id.into(),
    }
}

#[test]
fn plays_into_its_windows_mixer_without_an_output_of_its_own() {
    let window = Mixer::detached(48_000);
    let mut routing = Routing::new();
    assert!(routing.own().is_none() && routing.screen().is_none());
    let mixer = routing.route(Some(window.clone()), None, Some(device("screen")));
    assert!(Arc::ptr_eq(&mixer.unwrap(), &window));
    assert_eq!(routing.screen(), Some(&device("screen")));
    assert_eq!(routing.route(None, None, None).map(|_| ()), None, "nowhere");
    assert!(routing.screen().is_none());
}

/// With an output of its own, it plays into that output's mixer, not its
/// window's, and holds the output only while it plays through it.
#[gpui::test]
fn plays_through_an_output_of_its_own_and_lets_go_of_it_once_it_doesnt(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Settings::default());
        AudioEngine::start_silent(cx);
        let window = Mixer::detached(48_000);
        let lease = AudioEngine::lease(&device("tv"), cx).unwrap();
        let tv = lease.mixer().clone();
        let mut routing = Routing::new();
        let mixer = routing.route(Some(window.clone()), Some(lease), None);
        assert!(Arc::ptr_eq(&mixer.unwrap(), &tv), "not the window's");
        assert_eq!(routing.own(), Some(&device("tv")));
        assert_eq!(AudioEngine::other_outputs(cx), 1);

        // Routed again without it, it lets go of it, and it closes.
        let mixer = routing.route(Some(window.clone()), None, None);
        assert!(Arc::ptr_eq(&mixer.unwrap(), &window));
        assert!(routing.own().is_none());
        assert_eq!(AudioEngine::other_outputs(cx), 0);

        // As it closes, too.
        let lease = AudioEngine::lease(&device("tv"), cx).unwrap();
        routing.route(Some(window), Some(lease), None);
        routing.let_go_of_own();
        assert!(routing.own().is_none());
        assert_eq!(AudioEngine::other_outputs(cx), 0);
    });
}
