//! A casting protocol for tests, without a network.
//!
//! A test adds and removes the devices. A device does what it is told and
//! records each call. The test can also set what the device reports.

use std::net::Ipv4Addr;
use std::sync::Arc;

use parking_lot::Mutex;
use stream_server::Profile;

use super::target::{
    Device, Error, Load, Played, Protocol, Session, Shows, State, Status, Subtitles, Target,
};
use crate::time::Seconds;

/// A call that a fake device received.
#[derive(Clone, PartialEq, Debug)]
pub enum Call {
    Load(Box<Load>),
    Play,
    Pause,
    Seek(f64),
    Volume(f32, bool),
    Subtitles(Option<Box<Subtitles>>),
    Played(Box<Played>),
    Step(bool),
    Next(Option<Box<Load>>),
    Stop,
}

/// The state of a fake device, which a test can read and change.
#[derive(Debug)]
pub struct Screen {
    pub calls: Vec<Call>,
    /// What the device reports. The position changes only when a call or the
    /// test sets it.
    pub status: Status,
    /// Whether the device is gone. Its session then returns [`Error::Gone`].
    pub gone: bool,
    /// The formats that the device plays.
    pub profile: Profile,
    /// Whether the device shows cover art.
    pub shows_cover: bool,
    /// The number of requests for the status.
    pub asked: u32,
    /// Whether the device can continue with another file by itself.
    pub takes_next: bool,
    /// The media to play next.
    pub next: Option<Load>,
    /// Whether the device starts the next media when its session asks for it.
    /// [`go_on`](Self::go_on) sets this.
    pub goes_on: bool,
}

impl Screen {
    /// Lets the device start its next media, as at the end of the current
    /// media.
    ///
    /// The session reports it when it next asks. Panics if there is no next
    /// media.
    pub fn go_on(&mut self) {
        assert!(self.next.is_some(), "something next");
        self.goes_on = true;
    }
}

/// Each device, and its side.
type Found = Vec<(Device, Arc<Mutex<Screen>>)>;

/// The fake protocol, with the devices that the test added.
#[derive(Clone)]
pub struct FakeTarget {
    kind: Protocol,
    devices: Arc<Mutex<Found>>,
}

impl Default for FakeTarget {
    fn default() -> Self {
        Self {
            kind: Protocol::Fake,
            devices: Arc::default(),
        }
    }
}

impl FakeTarget {
    /// Returns the protocol of devices that play the media themselves, as
    /// another Plays does. A device needs the [`Screen::profile`] of such a
    /// player too.
    pub fn of_players() -> Self {
        Self {
            kind: Protocol::Plays,
            ..Self::default()
        }
    }

    /// Adds a device on this computer.
    pub fn add(&self, name: &str, shows: Shows) -> Device {
        let mut devices = self.devices.lock();
        let device = Device {
            kind: self.kind,
            id: format!("fake-{}", devices.len()),
            name: name.to_owned(),
            shows,
            address: (Ipv4Addr::LOCALHOST, 0).into(),
        };
        let screen = Screen {
            calls: Vec::new(),
            status: Status {
                state: State::Paused,
                position: Seconds(0.0),
                at: None,
                duration: None,
                loaded: None,
                speed: 1.0,
            },
            gone: false,
            profile: Profile::default(),
            shows_cover: true,
            asked: 0,
            takes_next: false,
            next: None,
            goes_on: false,
        };
        devices.push((device.clone(), Arc::new(Mutex::new(screen))));
        device
    }

    /// Adds a device in the same way as [`add`](Self::add), but with the id
    /// `id`.
    pub fn add_as(&self, id: &str, name: &str, shows: Shows) -> Device {
        self.add(name, shows);
        let mut devices = self.devices.lock();
        let (device, _) = devices.last_mut().expect("the device added");
        id.clone_into(&mut device.id);
        device.clone()
    }

    /// Removes a device. It is no longer found, and its session returns
    /// [`Error::Gone`].
    pub fn remove(&self, device: &Device) {
        let mut devices = self.devices.lock();
        devices.retain(|(found, screen)| {
            let keep = !found.is(device);
            if !keep {
                screen.lock().gone = true;
            }
            keep
        });
    }

    /// Returns the state of a device. Panics if the test has not added it.
    pub fn screen(&self, device: &Device) -> Arc<Mutex<Screen>> {
        self.devices
            .lock()
            .iter()
            .find(|(found, _)| found.is(device))
            .map(|(_, screen)| Arc::clone(screen))
            .expect("a device the fake has")
    }
}

impl Target for FakeTarget {
    fn kind(&self) -> Protocol {
        self.kind
    }

    fn devices(&self) -> Vec<Device> {
        self.devices
            .lock()
            .iter()
            .map(|(device, _)| device.clone())
            .collect()
    }

    fn connect(&self, device: &Device) -> Result<Box<dyn Session>, Error> {
        let screen = self
            .devices
            .lock()
            .iter()
            .find(|(found, _)| found.is(device))
            .map(|(_, screen)| Arc::clone(screen))
            .ok_or(Error::Gone)?;
        Ok(Box::new(FakeSession { screen }))
    }
}

struct FakeSession {
    screen: Arc<Mutex<Screen>>,
}

impl FakeSession {
    /// Note the call, and change what the device says as `change` does:
    /// a change a test may wait for.
    fn told(&mut self, call: Call, change: impl FnOnce(&mut Status)) -> Result<(), Error> {
        let mut screen = self.screen.lock();
        if screen.gone {
            return Err(Error::Gone);
        }
        screen.calls.push(call);
        change(&mut screen.status);
        drop(screen);
        crate::testing::changed();
        Ok(())
    }
}

impl Session for FakeSession {
    fn profile(&self) -> Profile {
        self.screen.lock().profile.clone()
    }

    fn shows_cover(&self) -> bool {
        self.screen.lock().shows_cover
    }

    fn load(&mut self, load: &Load) -> Result<(), Error> {
        self.told(Call::Load(Box::new(load.clone())), |status| {
            *status = Status {
                state: if load.autoplay {
                    State::Playing
                } else {
                    State::Paused
                },
                position: Seconds(load.start),
                at: None,
                duration: load.duration.map(Seconds),
                loaded: None,
                speed: load.played.as_ref().map_or(1.0, |played| played.speed),
            }
        })
    }

    fn play(&mut self) -> Result<(), Error> {
        self.told(Call::Play, |status| status.state = State::Playing)
    }

    fn pause(&mut self) -> Result<(), Error> {
        self.told(Call::Pause, |status| status.state = State::Paused)
    }

    fn seek(&mut self, time: Seconds) -> Result<(), Error> {
        self.told(Call::Seek(time.0), |status| status.position = time)
    }

    fn set_volume(&mut self, volume: f32, muted: bool) -> Result<(), Error> {
        self.told(Call::Volume(volume, muted), |_| {})
    }

    fn set_subtitles(&mut self, subtitles: Option<&Subtitles>) -> Result<(), Error> {
        self.told(Call::Subtitles(subtitles.cloned().map(Box::new)), |_| {})
    }

    fn set_played(&mut self, played: &Played) -> Result<(), Error> {
        let speed = played.speed;
        self.told(Call::Played(Box::new(played.clone())), |status| {
            status.speed = speed;
        })
    }

    fn step(&mut self, forward: bool) -> Result<(), Error> {
        self.told(Call::Step(forward), |status| status.state = State::Paused)
    }

    fn takes_next(&self) -> bool {
        self.screen.lock().takes_next
    }

    fn set_next(&mut self, next: Option<&Load>) -> Result<(), Error> {
        self.told(Call::Next(next.cloned().map(Box::new)), |_| {})?;
        self.screen.lock().next = next.cloned();
        Ok(())
    }

    fn take_went_on(&mut self) -> bool {
        let mut screen = self.screen.lock();
        if !std::mem::take(&mut screen.goes_on) {
            return false;
        }
        let next = screen.next.take().expect("something next");
        screen.status = Status {
            state: State::Playing,
            position: Seconds(next.start),
            at: None,
            duration: next.duration.map(Seconds),
            loaded: None,
            speed: 1.0,
        };
        true
    }

    fn stop(&mut self) -> Result<(), Error> {
        self.told(Call::Stop, |status| status.state = State::Paused)
    }

    fn status(&mut self) -> Result<Status, Error> {
        let mut screen = self.screen.lock();
        screen.asked += 1;
        if screen.gone {
            Err(Error::Gone)
        } else {
            Ok(screen.status)
        }
    }
}
