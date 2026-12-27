//! The place where the sound of a mixer goes.
//!
//! An [`AudioOutput`] plays a mixer through an output device of the system,
//! through an AirPlay speaker, or nowhere. If no device is available, the
//! output still runs the mixer in time. The players then continue without
//! sound, and are at the correct position when a device is available again.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use airplay::{AudioStream, Command, Event as ReceiverEvent, NowPlaying};
use anyhow::{Context as _, Result, anyhow};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{
    DeviceDescription, DeviceId, ErrorKind, FromSample, InterfaceType, SampleFormat, SizedSample,
};
use futures::channel::mpsc::Receiver;
use parking_lot::Mutex;

use super::audio::{Mixer, SOURCE_CHANNELS};
use super::clock::Time;

/// The rate a mixer starts at, before there is a device to ask.
const FIRST_RATE: u32 = 48_000;

/// How often the mixer runs while something plays and nothing hears it.
const SILENT_PERIOD: Duration = Duration::from_millis(10);
/// Frames an output callback mixes at a time: what most devices ask for
/// at once, and more.
const MAX_CALLBACK_FRAMES: usize = 8192;
/// Frames in each packet sent to an AirPlay speaker, mixed at a time.
const SPEAKER_FRAMES: usize = 352;
/// How long an AirPlay speaker plays without an error before the format it
/// plays in is taken to work there.
const SETTLED_AFTER: u32 = 10;
/// What the ALSA names of BlueALSA's outputs, Bluetooth devices', start
/// with: `bluealsa`, `bluealsa:DEV=…,PROFILE=a2dp`.
const BLUEALSA: &str = "bluealsa";

/// An output device of the system.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DeviceInfo {
    /// The id of the device. It stays the same when the program starts again.
    /// It is the text form of the `DeviceId` of the `cpal` crate.
    pub id: String,
    /// The name of the device, to show to the user.
    pub name: String,
    /// Whether the device is connected by Bluetooth. On Linux, this is only
    /// known for the outputs of BlueALSA.
    pub bluetooth: bool,
    /// Whether the device is the built-in speakers of the computer, and not
    /// headphones that are plugged into it. This is always `false` on systems
    /// other than macOS.
    pub built_in_speakers: bool,
}

/// Creates a mixer for an [`AudioOutput`].
///
/// You can create the mixer first, so that players can use it while another
/// thread creates the output. The mixer starts at 48,000 Hz and changes to the
/// sample rate of the device when the output opens it.
///
/// `master_volume` is from 0.0 to 1.0. `time` is the clock for the times when
/// the mixer plays nowhere.
pub fn mixer(master_volume: f32, time: Time) -> Arc<Mixer> {
    Mixer::on(FIRST_RATE, master_volume, time)
}

/// Returns every connected output device that can play.
///
/// This can be slow, because ALSA on Linux opens each device to check it. Do
/// not call it on the UI thread.
pub fn devices() -> Vec<DeviceInfo> {
    os::devices()
}

/// Every output device connected now that can play.
fn listed() -> Vec<DeviceInfo> {
    match cpal::default_host().output_devices() {
        Ok(devices) => devices
            .filter(can_play)
            .filter_map(|device| {
                let id = device.id().ok()?;
                let description = device.description().ok();
                Some(DeviceInfo {
                    name: description
                        .as_ref()
                        .map_or_else(|| device.to_string(), |d| d.name().to_owned()),
                    bluetooth: is_bluetooth(&id, description.as_ref()),
                    built_in_speakers: os::is_built_in_speakers(id.id()),
                    id: id.to_string(),
                })
            })
            .collect(),
        Err(err) => {
            log::warn!("can't list the audio outputs: {err}");
            Vec::new()
        }
    }
}

/// Whether device `id`, described so, is connected by Bluetooth: as macOS
/// says, which cpal doesn't ask, or as cpal describes it elsewhere.
fn is_bluetooth(id: &DeviceId, description: Option<&DeviceDescription>) -> bool {
    os::is_bluetooth(id.id()) || description.is_some_and(described_bluetooth)
}

/// Whether a device described so is connected by Bluetooth: on Windows, by
/// the bus its endpoint is on; on Linux, a BlueALSA output. Those PipeWire
/// and PulseAudio play through are behind their one ALSA output, so there's
/// no telling.
fn described_bluetooth(description: &DeviceDescription) -> bool {
    description.interface_type() == InterfaceType::Bluetooth
        || description
            .driver()
            .is_some_and(|driver| driver.starts_with(BLUEALSA))
}

/// Whether `device` has a format to play in, as ALSA lists plugins that
/// have nothing behind them. One busy (playing for another, or for Plays
/// itself) still can.
fn can_play(device: &cpal::Device) -> bool {
    match device.default_output_config() {
        Ok(_) => true,
        Err(err) => err.kind() == ErrorKind::DeviceBusy,
    }
}

/// Returns `true` if the device with this id is connected. With `None`,
/// returns `true` if the system has a default output device.
pub fn is_connected(id: Option<&str>) -> bool {
    find(id).is_some()
}

/// Device `id`, or the system's default output.
fn find(id: Option<&str>) -> Option<cpal::Device> {
    let host = cpal::default_host();
    match id {
        None => host.default_output_device(),
        Some(id) => host.device_by_id(&id.parse::<DeviceId>().ok()?),
    }
}

fn name(device: &cpal::Device) -> String {
    device
        .description()
        .map(|d| d.name().to_owned())
        .unwrap_or_else(|_| device.to_string())
}

/// Frames of latency in `device`'s output streams: how long after the
/// device takes a sample it is heard, beyond its own latency and safety
/// offset, which cpal counts already when it says when a buffer plays.
/// Bluetooth and AirPlay outputs report most of their delay here, AirPlay
/// about two seconds of it. Only on macOS; 0 elsewhere.
fn stream_latency(device: &cpal::Device) -> u32 {
    os::device_latency(device)
}

/// Calls `changed` each time an output device is connected or disconnected.
///
/// The calls come from a thread of the system, for as long as the program
/// runs. Only macOS reports these changes. On other systems `changed` is never
/// called, so read the list of [`devices`] again when you show it.
pub fn watch_devices(changed: Box<dyn Fn() + Send + Sync>) {
    os::watch_devices(changed);
}

#[cfg(target_os = "macos")]
#[path = "output+macos.rs"]
mod os;
#[cfg(not(target_os = "macos"))]
#[path = "output+linux.rs"]
mod os;

/// The device or speaker that an output plays through.
#[derive(Clone, PartialEq, Debug)]
pub struct Playing {
    /// The id of the requested device. `None` is the default device of the
    /// system. Where the system supports it, the sound then follows a change
    /// of the default device.
    pub id: Option<String>,
    /// The name of the device, to show to the user.
    pub name: String,
    /// The sample rate in Hz.
    pub rate: u32,
    /// The number of channels.
    pub channels: u16,
}

/// Something that happened to the device that an output plays through.
///
/// An audio thread reports these events, and the application must act on them.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum DeviceEvent {
    /// The device was disconnected, or its stream failed. Play through another
    /// device, or open this one again.
    Lost,
    /// The default device of the system changed, and the stream moved to the
    /// new device. Call [`AudioOutput::followed_default`].
    Followed,
    /// An AirPlay speaker played for ten seconds without an error, so its
    /// audio format works. This event comes once.
    Settled,
    /// The user requested this command on an AirPlay speaker, with its
    /// buttons, its touch surface or its remote control.
    Asked(Command),
    /// The user changed the volume on an AirPlay speaker that leaves its
    /// volume to the sender. The value is from 0.0 to 1.0.
    ///
    /// The current stream uses the new volume from now on. A later stream does
    /// not know it, so the application must pass it on.
    Volume(f32),
}

/// The reason that an output cannot play through a device.
#[derive(Debug)]
pub enum OpenError {
    /// The device is not connected. For the default device, the system has no
    /// output device.
    Missing,
    /// The device is connected, but it must first be paired with the PIN that
    /// it shows. Some AirPlay receivers require this.
    NeedsPin,
    /// The device is connected, but it requires its password first.
    NeedsPassword,
    /// The device is connected, but it did not play, for the reason given.
    Failed(anyhow::Error),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing => f.write_str("not connected"),
            Self::NeedsPin => f.write_str("it needs to be paired with the PIN it shows"),
            Self::NeedsPassword => f.write_str("it asks for its password"),
            Self::Failed(err) => write!(f, "{err:#}"),
        }
    }
}

/// The media information that a speaker shows while it plays.
///
/// Any thread can set it. The thread that sends sound to the speaker reads it,
/// and tells the speaker about each change once. A speaker that is connected
/// later gets the current information.
#[derive(Default)]
pub struct Showing {
    now: Mutex<Option<NowPlaying>>,
    /// Counts the changes.
    changes: AtomicU64,
}

impl Showing {
    /// Sets what plays now. `None` means that nothing plays.
    pub fn set(&self, now: Option<NowPlaying>) {
        let mut shown = self.now.lock();
        if *shown != now {
            *shown = now;
            self.changes.fetch_add(1, Ordering::Release);
        }
    }

    /// Returns what plays now, or `None` if nothing plays.
    pub fn now(&self) -> Option<NowPlaying> {
        self.now.lock().clone()
    }

    /// What plays, if it changed since change `seen`, which it moves on.
    fn changed(&self, seen: &mut u64) -> Option<Option<NowPlaying>> {
        let changes = self.changes.load(Ordering::Acquire);
        if changes == *seen {
            return None;
        }
        let now = self.now.lock();
        *seen = self.changes.load(Ordering::Acquire);
        Some(now.clone())
    }
}

/// A mixer, and the device or speaker that plays it.
///
/// The type is not `Send`, because the audio stream of some systems is not. It
/// must stay on the thread that created it. That thread blocks while a device
/// opens, so give each output its own thread.
pub struct AudioOutput {
    mixer: Arc<Mixer>,
    sink: Sink,
    /// What plays through it, for a speaker to show.
    showing: Arc<Showing>,
}

enum Sink {
    Device {
        /// Plays while it is kept.
        _stream: cpal::Stream,
        playing: Playing,
        /// The device's stream latency, in frames, read when the stream
        /// works out when what it mixes is heard.
        stream_latency: Arc<AtomicU32>,
    },
    Speaker(Speaker),
    Silent(Silent),
}

impl AudioOutput {
    /// Creates an output for a mixer that [`mixer`] creates. It plays nowhere
    /// until you select a device or a speaker.
    pub fn with_mixer(mixer: Arc<Mixer>) -> Self {
        let sink = Sink::Silent(Silent::start(mixer.clone()));
        Self {
            mixer,
            sink,
            showing: Arc::default(),
        }
    }

    /// Sets the media information that an AirPlay speaker shows. It applies to
    /// speakers that are connected after this call.
    pub fn with_showing(self, showing: Arc<Showing>) -> Self {
        Self { showing, ..self }
    }

    /// Returns the device or speaker that the output plays through, or `None`
    /// if it plays nowhere.
    pub fn playing(&self) -> Option<&Playing> {
        match &self.sink {
            Sink::Device { playing, .. } => Some(playing),
            Sink::Speaker(speaker) => Some(&speaker.playing),
            Sink::Silent(_) => None,
        }
    }

    /// Plays through the device with this id, or through the default device of
    /// the system if `id` is `None`.
    ///
    /// The id is the [`DeviceInfo::id`] of the device. The mixer changes to
    /// the sample rate of the device. From now on, `on_event` gets the events
    /// of the device.
    ///
    /// # Errors
    ///
    /// Returns an error if the device is not connected or does not play. The
    /// output then plays nowhere.
    pub fn play_through(
        &mut self,
        id: Option<&str>,
        on_event: impl Fn(DeviceEvent) + Send + 'static,
    ) -> Result<&Playing, OpenError> {
        // Let go of the old device first: some can only be opened once.
        self.play_nowhere();
        let device = find(id).ok_or(OpenError::Missing)?;
        let stream_latency = Arc::new(AtomicU32::new(stream_latency(&device)));
        let (stream, playing) = open(&device, id, &self.mixer, stream_latency.clone(), on_event)
            .map_err(OpenError::Failed)?;
        log::info!(
            "audio output: {} @ {} Hz, {} channels, {} frames of stream latency",
            playing.name,
            playing.rate,
            playing.channels,
            stream_latency.load(Ordering::Relaxed)
        );
        // Two can't mix at once: each would take sound from the other.
        if let Sink::Silent(silent) = &mut self.sink {
            silent.stop();
        }
        if let Err(err) = stream.play() {
            self.sink = Sink::Silent(Silent::start(self.mixer.clone()));
            return Err(OpenError::Failed(
                anyhow::Error::new(err).context("starting the audio stream"),
            ));
        }
        self.sink = Sink::Device {
            _stream: stream,
            playing,
            stream_latency,
        };
        Ok(self.playing().expect("it was just set"))
    }

    /// Plays through an AirPlay speaker that is connected as `stream`.
    ///
    /// `events` reports the events of the connection, and `on_event` gets the
    /// ones that the application must act on. `id` and `name` describe the
    /// speaker in [`playing`](Self::playing). The mixer changes to the sample
    /// rate of the stream, and mixes each packet when it is due.
    ///
    /// # Errors
    ///
    /// Returns an error if the system cannot start the thread that sends the
    /// sound. The output then plays nowhere.
    pub fn play_to_speaker(
        &mut self,
        stream: AudioStream,
        events: Receiver<ReceiverEvent>,
        id: String,
        name: String,
        on_event: impl Fn(DeviceEvent) + Send + 'static,
    ) -> Result<&Playing, OpenError> {
        self.play_nowhere();
        let format = stream.format();
        let rate = format.rate();
        let playing = Playing {
            id: Some(id),
            name,
            rate,
            channels: SOURCE_CHANNELS as u16,
        };
        self.mixer.set_sample_rate(rate);
        // Two can't mix at once: each would take sound from the other.
        if let Sink::Silent(silent) = &mut self.sink {
            silent.stop();
        }
        let showing = self.showing.clone();
        match Speaker::start(
            self.mixer.clone(),
            stream,
            events,
            showing,
            playing,
            on_event,
        ) {
            Ok(speaker) => {
                log::info!(
                    "audio output: AirPlay speaker {} in {format}",
                    speaker.playing.name
                );
                self.sink = Sink::Speaker(speaker);
                Ok(self.playing().expect("it was just set"))
            }
            Err(err) => {
                self.sink = Sink::Silent(Silent::start(self.mixer.clone()));
                Err(OpenError::Failed(
                    anyhow::Error::new(err).context("starting to send to the speaker"),
                ))
            }
        }
    }

    /// Disconnects from the device or speaker. The mixer continues in time
    /// without sound until you select another output.
    pub fn play_nowhere(&mut self) {
        if !matches!(self.sink, Sink::Silent(_)) {
            // The old one stops before the new one starts, so the two
            // never mix at once.
            self.sink = Sink::Silent(Silent::stopped());
            self.sink = Sink::Silent(Silent::start(self.mixer.clone()));
        }
    }

    /// Reads the name and the latency of the new default device.
    ///
    /// Call this after [`DeviceEvent::Followed`]. It does nothing if the
    /// output does not play through the default device.
    pub fn followed_default(&mut self) {
        if let Sink::Device {
            playing,
            stream_latency: latency,
            ..
        } = &mut self.sink
            && playing.id.is_none()
            && let Some(device) = find(None)
        {
            playing.name = name(&device);
            latency.store(stream_latency(&device), Ordering::Relaxed);
            log::info!(
                "audio output followed the default to {}, {} frames of stream latency",
                playing.name,
                latency.load(Ordering::Relaxed)
            );
        }
    }
}

/// A stream from `mixer` to `device` (asked for as `id`), not started yet,
/// heard `stream_latency` frames after cpal says it plays.
fn open(
    device: &cpal::Device,
    id: Option<&str>,
    mixer: &Arc<Mixer>,
    stream_latency: Arc<AtomicU32>,
    on_event: impl Fn(DeviceEvent) + Send + 'static,
) -> Result<(cpal::Stream, Playing)> {
    let supported = device
        .default_output_config()
        .context("asking the output for its format")?;
    let sample_format = supported.sample_format();
    let config = supported.config();
    let playing = Playing {
        id: id.map(str::to_owned),
        name: name(device),
        rate: config.sample_rate,
        channels: config.channels,
    };
    mixer.set_sample_rate(config.sample_rate);
    let on_error = on_stream_error(on_event);
    let mixer = mixer.clone();
    let stream = match sample_format {
        SampleFormat::F32 => build::<f32>(device, config, mixer, stream_latency, on_error),
        SampleFormat::F64 => build::<f64>(device, config, mixer, stream_latency, on_error),
        SampleFormat::I16 => build::<i16>(device, config, mixer, stream_latency, on_error),
        SampleFormat::I32 => build::<i32>(device, config, mixer, stream_latency, on_error),
        SampleFormat::U16 => build::<u16>(device, config, mixer, stream_latency, on_error),
        SampleFormat::U8 => build::<u8>(device, config, mixer, stream_latency, on_error),
        SampleFormat::I8 => build::<i8>(device, config, mixer, stream_latency, on_error),
        other => Err(anyhow!("unsupported output sample format {other:?}")),
    }?;
    Ok((stream, playing))
}

/// What a stream does with what cpal tells of it: a device changed or
/// lost goes to `on_event`. Other errors cpal goes on from, and some come
/// at every poll for a while: ALSA's PulseAudio plugin, as alsa-plugins
/// 1.2.7.1 has it, says "no timing data yet" as an I/O error till a new
/// stream has some. So the first is said as a warning, the rest at debug,
/// and how many came as the stream closes, as cpal lets go of this.
fn on_stream_error(
    on_event: impl Fn(DeviceEvent) + Send + 'static,
) -> impl FnMut(cpal::Error) + Send + 'static {
    let mut errors = StreamErrors(0);
    move |err: cpal::Error| match err.kind() {
        ErrorKind::DeviceChanged => on_event(DeviceEvent::Followed),
        ErrorKind::DeviceNotAvailable
        | ErrorKind::StreamInvalidated
        | ErrorKind::HostUnavailable => {
            log::warn!("audio output lost: {err}");
            on_event(DeviceEvent::Lost);
        }
        _ => errors.note(&err),
    }
}

/// How many errors a stream had that cpal went on from.
struct StreamErrors(usize);

impl StreamErrors {
    fn note(&mut self, err: &cpal::Error) {
        self.0 += 1;
        if self.0 == 1 {
            log::warn!("audio stream error: {err}");
        } else {
            log::debug!("audio stream error again: {err}");
        }
    }
}

impl Drop for StreamErrors {
    fn drop(&mut self) {
        if self.0 > 1 {
            log::info!("the audio stream had {} errors", self.0);
        }
    }
}

fn build<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mixer: Arc<Mixer>,
    stream_latency: Arc<AtomicU32>,
    on_error: impl FnMut(cpal::Error) + Send + 'static,
) -> Result<cpal::Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = config.channels as usize;
    let sample_rate = f64::from(config.sample_rate);
    // Made before, so the callback doesn't allocate.
    let mut mix = vec![0.0f32; MAX_CALLBACK_FRAMES * SOURCE_CHANNELS];

    let stream = device.build_output_stream::<T, _, _>(
        config,
        move |out: &mut [T], info: &cpal::OutputCallbackInfo| {
            let frames = out.len() / channels;
            let timestamp = info.timestamp();
            let latency = timestamp
                .playback
                .checked_duration_since(timestamp.callback)
                .map(|d| d.as_secs_f64())
                .unwrap_or(frames as f64 / sample_rate)
                + f64::from(stream_latency.load(Ordering::Relaxed)) / sample_rate;
            fill(out, channels, &mut mix, &mixer, latency, sample_rate);
        },
        on_error,
        None,
    )?;
    Ok(stream)
}

/// Fill `out`, `channels` to a frame at `sample_rate`, with what `mixer`
/// mixes, heard `latency` seconds from now: as much at a time as `mix`
/// holds, so a device asking for more at once than it was made for is
/// filled without allocating.
fn fill<T: SizedSample + FromSample<f32>>(
    out: &mut [T],
    channels: usize,
    mix: &mut [f32],
    mixer: &Mixer,
    latency: f64,
    sample_rate: f64,
) {
    let most = mix.len() / SOURCE_CHANNELS;
    for (n, out) in out.chunks_mut(most * channels).enumerate() {
        let frames = out.len() / channels;
        let mix = &mut mix[..frames * SOURCE_CHANNELS];
        // Each part is heard after the one before.
        let later = (n * most) as f64 / sample_rate;
        mixer.mix(mix, latency + later, Instant::now());
        for (frame, lr) in out
            .chunks_exact_mut(channels)
            .zip(mix.as_chunks::<SOURCE_CHANNELS>().0)
        {
            let l = lr[0].clamp(-1.0, 1.0);
            let r = lr[1].clamp(-1.0, 1.0);
            if channels == 1 {
                frame[0] = T::from_sample((l + r) * 0.5);
            } else {
                frame[0] = T::from_sample(l);
                frame[1] = T::from_sample(r);
                for extra in &mut frame[2..] {
                    *extra = T::from_sample(0.0f32);
                }
            }
        }
    }
}

/// Mixes into an AirPlay speaker's stream on a thread of its own, a
/// packet at a time as each is due, telling the mixer when what it mixes
/// is heard; stops when dropped, ending the stream.
struct Speaker {
    playing: Playing,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Speaker {
    fn start(
        mixer: Arc<Mixer>,
        mut stream: AudioStream,
        mut events: Receiver<ReceiverEvent>,
        showing: Arc<Showing>,
        playing: Playing,
        on_event: impl Fn(DeviceEvent) + Send + 'static,
    ) -> std::io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        stream.set_cancel_flag(Arc::clone(&stop));
        let name = playing.name.clone();
        let thread = std::thread::Builder::new()
            .name("airplay speaker".into())
            .spawn({
                let stop = stop.clone();
                move || {
                    let speaking = Speaking {
                        mixer: &mixer,
                        showing: &showing,
                        stop: &stop,
                        name: &name,
                    };
                    if let Err(why) = speak(speaking, &mut stream, &mut events, &on_event) {
                        log::warn!("audio output lost: AirPlay speaker {name}: {why}");
                        on_event(DeviceEvent::Lost);
                    }
                    stream.stop();
                }
            })?;
        Ok(Self {
            playing,
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// What a speaker's thread goes by: the mixer it mixes, what it shows,
/// till when, and the speaker's name, for the log.
struct Speaking<'a> {
    mixer: &'a Mixer,
    showing: &'a Showing,
    stop: &'a AtomicBool,
    name: &'a str,
}

/// Mix into `stream` until `stop`: each packet as it's due, which `write`
/// waits for, so the mixer keeps the speaker's time. Before each, tell the
/// speaker what plays, if that changed: the packets it holds up, sent late,
/// are sent at once after, well ahead of when they're heard. `on_event` is
/// told once it's played `SETTLED_AFTER` seconds, what the speaker asks for
/// as it asks, and the volume it's set to on the speaker itself, if it
/// leaves that to us. Why it went, if it did.
fn speak(
    speaking: Speaking<'_>,
    stream: &mut AudioStream,
    events: &mut Receiver<ReceiverEvent>,
    on_event: &dyn Fn(DeviceEvent),
) -> Result<(), String> {
    let Speaking {
        mixer,
        showing,
        stop,
        name,
    } = speaking;
    let mut mix = vec![0.0f32; SPEAKER_FRAMES * SOURCE_CHANNELS];
    // Frames still to play till it's settled, none once it has.
    let mut unsettled = Some(u64::from(stream.format().rate() * SETTLED_AFTER));
    let mut shown = 0;
    while !stop.load(Ordering::Relaxed) {
        while let Ok(event) = events.try_recv() {
            match event {
                ReceiverEvent::Command(command) => on_event(DeviceEvent::Asked(command)),
                ReceiverEvent::Volume(volume) => {
                    if stream.note_speaker_volume(volume) {
                        on_event(DeviceEvent::Volume(volume));
                    }
                }
                ReceiverEvent::Gone => return Err("it went away".into()),
            }
        }
        if let Some(now) = showing.changed(&mut shown)
            && let Err(err) = stream.show(now.as_ref())
        {
            log::info!("AirPlay speaker {name} wasn't told what plays: {err}");
        }
        let now = stream.clock().now();
        // Mixed now, it's heard as the next frame written is: the
        // speaker's latency, and what it says it adds, from when it's due.
        let heard = stream
            .heard_at(stream.frames())
            .unwrap_or_else(|| now + stream.latency());
        mixer.mix(
            &mut mix,
            heard.saturating_duration_since(now).as_secs_f64(),
            now,
        );
        match stream.write(&mix) {
            // Given up as it's to stop.
            Err(_) if stop.load(Ordering::Relaxed) => break,
            sent => sent.map_err(|err| err.to_string())?,
        }
        if let Some(left) = unsettled {
            unsettled = left
                .checked_sub(SPEAKER_FRAMES as u64)
                .filter(|left| *left > 0);
            if unsettled.is_none() {
                on_event(DeviceEvent::Settled);
            }
        }
    }
    Ok(())
}

/// Runs a mixer in time with nothing to hear it, so its players keep
/// playing, sleeping while nothing plays; stops when dropped.
struct Silent {
    stop: Arc<AtomicBool>,
    /// Its mixer, rung to see it's told to stop, or let go of by a test
    /// that mixed it in place of a thread.
    mixer: Option<Arc<Mixer>>,
    thread: Option<JoinHandle<()>>,
}

impl Silent {
    fn start(mixer: Arc<Mixer>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        // In a test, on the time of its UI or a time the test steps, it
        // plays as far as the test moves that time on, which mixes it then.
        if mixer.hand_to_test() {
            return Self {
                stop,
                mixer: Some(mixer),
                thread: None,
            };
        }
        let thread = std::thread::Builder::new()
            .name("silent audio".into())
            .spawn({
                let stop = stop.clone();
                let mixer = Arc::clone(&mixer);
                move || {
                    let time = mixer.time().clone();
                    let mut mix = Vec::new();
                    let mut since = time.now();
                    // Frames due, as the rate doesn't divide the period.
                    let mut due = 0.0;
                    while !stop.load(Ordering::Relaxed) {
                        // Nothing went by while nothing played.
                        if mixer.sleep_till_played(&stop) {
                            since = time.now();
                            due = 0.0;
                            continue;
                        }
                        std::thread::sleep(SILENT_PERIOD);
                        let now = time.now();
                        due += (now - since).as_secs_f64() * f64::from(mixer.sample_rate());
                        let frames = due as usize;
                        due -= frames as f64;
                        mix.resize(frames * SOURCE_CHANNELS, 0.0);
                        // What it mixes went by since `since`.
                        mixer.mix(&mut mix, 0.0, since);
                        since = now;
                    }
                }
            })
            .inspect_err(|err| log::error!("can't keep time without audio: {err}"))
            .ok();
        Self {
            stop,
            mixer: Some(mixer),
            thread,
        }
    }
}

impl Silent {
    /// One that doesn't run: what an output plays through while the last
    /// is stopped and the next not started.
    fn stopped() -> Self {
        Self {
            stop: Arc::new(AtomicBool::new(true)),
            mixer: None,
            thread: None,
        }
    }

    /// Stop mixing, once it has.
    fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(mixer) = self.mixer.take() {
            mixer.ring();
            mixer.let_go_by_test();
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Silent {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
#[path = "tests/output.rs"]
mod tests;
