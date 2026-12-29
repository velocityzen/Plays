//! The sound of a preview, through the default output device.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use media::clock::Time;
use media::output::{self, DeviceEvent};
use media::{AudioOutput, Mixer};

/// How often a device that fails is opened again.
const REOPENINGS: u32 = 3;

/// The sound output of a preview. It stops when you drop it.
pub struct Sound {
    mixer: Arc<Mixer>,
    /// To the thread with the device, once [`play`](Self::play) starts it.
    orders: Option<Sender<Order>>,
}

enum Order {
    /// Something happened to the device.
    Device(DeviceEvent),
    /// The preview is gone.
    Stop,
}

impl Sound {
    /// Creates the sound output, without a device. A preview that Quick Look
    /// prepares in advance needs none.
    pub fn new() -> Self {
        Self {
            mixer: output::mixer(Time::System),
            orders: None,
        }
    }

    /// Opens the device in the background, unless it is open.
    pub fn play(&mut self) {
        if self.orders.is_some() {
            return;
        }
        let (orders, ordered) = mpsc::channel();
        self.orders = Some(orders.clone());
        let mixer = self.mixer.clone();
        // The thread that opens a device waits for it, and keeps it.
        let thread = thread::Builder::new()
            .name("preview sound".into())
            .spawn(move || play(mixer, &orders, &ordered));
        if let Err(error) = thread {
            log::error!("the preview has no sound: {error}");
        }
    }

    /// Returns the mixer, for the player of the preview.
    pub fn mixer(&self) -> Arc<Mixer> {
        self.mixer.clone()
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        if let Some(orders) = &self.orders {
            // The thread is gone already if it could not start.
            let _ = orders.send(Order::Stop);
        }
    }
}

/// Plays `mixer` through the default device until `ordered` says to stop. The
/// mixer runs in time without a device too, so the picture always plays.
fn play(mixer: Arc<Mixer>, orders: &Sender<Order>, ordered: &Receiver<Order>) {
    let mut output = AudioOutput::with_mixer(mixer);
    let open = |output: &mut AudioOutput| {
        let orders = orders.clone();
        let told = move |event| {
            let _ = orders.send(Order::Device(event));
        };
        if let Err(error) = output.play_through(None, told) {
            log::warn!("the preview has no sound: {error}");
        }
    };
    open(&mut output);
    let mut reopenings = 0;
    while let Ok(Order::Device(event)) = ordered.recv() {
        match event {
            DeviceEvent::Followed => output.followed_default(),
            DeviceEvent::Lost if reopenings < REOPENINGS => {
                reopenings += 1;
                open(&mut output);
            }
            DeviceEvent::Lost => output.play_nowhere(),
            // Only AirPlay speakers report these.
            DeviceEvent::Settled | DeviceEvent::Asked(_) | DeviceEvent::Volume(_) => {}
        }
    }
}
