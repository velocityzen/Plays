//! A test's hooks into the audio engine: the Bluetooth devices being
//! connected, for a test to wait for, and engines and devices made for
//! tests.

use std::sync::atomic::AtomicUsize;

use super::*;

/// The Bluetooth devices `AudioEngine::connect_bluetooth` is connecting, for a
/// test to wait for before it looks at what was asked to connect: each one
/// connected is a change.
pub static BRINGING: AtomicUsize = AtomicUsize::new(0);

/// A test's hooks.
pub(crate) struct Hooked;

impl Hooks for Hooked {
    /// One more is being connected.
    fn bringing() {
        BRINGING.fetch_add(1, Ordering::SeqCst);
    }

    /// One fewer is, which is a change.
    fn brought() {
        BRINGING.fetch_sub(1, Ordering::SeqCst);
        crate::testing::changed();
    }
}

impl Bluetooth {
    /// None paired.
    pub const NONE: Self = Self {
        paired: Vec::new,
        connect: |address| Err(format!("{address} isn't paired")),
    };
}

impl AudioEngine {
    /// The mixers run in time, but play nowhere, never list or open a
    /// device, and don't follow settings.
    pub(crate) fn start_silent(cx: &mut App) {
        let time = Time::of(cx.background_executor());
        let settings = cx.global::<Settings>();
        let (events, _) = unbounded();
        cx.set_global(Self {
            main: Output::new(
                settings,
                settings.audio_output.clone(),
                "Silent in tests",
                &events,
                time,
            ),
            others: Vec::new(),
            generation: 0,
            listed: Vec::new(),
            listing: 0,
            shown: 0,
            events,
            devices: None,
        });
    }

    /// Mix what its outputs that play nowhere play in the `by` the app's
    /// clock just moved on by.
    pub fn mix_for(by: Duration, cx: &App) {
        let Some(engine) = cx.try_global::<Self>() else {
            return;
        };
        engine.main.mixer.mix_driven(by);
        for other in engine.others() {
            other.output.lock().mixer.mix_driven(by);
        }
    }

    /// List `devices` as the outputs connected.
    pub fn set_devices(devices: Vec<DeviceInfo>, cx: &mut App) {
        cx.global_mut::<Self>().listed = devices;
    }

    /// How many outputs blocks and windows play through besides the app's.
    pub fn other_outputs(cx: &App) -> usize {
        cx.global::<Self>().others().count()
    }

    /// Whether the app's output looks for the device it wants to be back,
    /// or to try it again.
    pub fn looks_for_device(cx: &App) -> bool {
        cx.global::<Self>().main.watch.is_some()
    }
}
