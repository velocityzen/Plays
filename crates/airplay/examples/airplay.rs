//! By hand, against real receivers on the network:
//!
//! ```text
//! cargo run -p airplay --example airplay -- list
//! cargo run -p airplay --example airplay -- screen "Living Room"
//! cargo run -p airplay --example airplay -- pair "Living Room" tv.pairing
//! cargo run -p airplay --example airplay -- play "Living Room" http://…/clip.mp4 tv.pairing
//! cargo run -p airplay --example airplay -- play "Apple TV" http://…/clip.mp4 tv.pairing 1234
//! cargo run -p airplay --example airplay -- tone Kitchen 0.2
//! ```
//!
//! `screen` says what the TV's `/info` says its screen shows; `pair` asks
//! for the PIN the TV shows, or its password, hidden as it's typed, and
//! keeps what pairing leaves in the file, for its owner alone;
//! `play` has the TV play the URL to the end, or for two minutes, giving
//! the code it showed when paired with to a TV that asks for it; `tone`
//! plays two seconds of a quiet tone at the volume given, then puts the
//! volume back.

use std::error::Error;
use std::io::BufRead;
use std::thread;
use std::time::{Duration, Instant};

use airplay::{
    AudioStream, Browser, Credentials, Device, Devices, Pairing, PasswordPairing, PinPairing,
    PlaybackState, Screen, Sender, VideoSession,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args.as_slice() {
        ["list"] => list(),
        ["screen", name] => screen(name),
        ["pair", name, file] => pair(name, file),
        ["play", name, url] => play(name, url, None, None),
        ["play", name, url, file] => play(name, url, Some(file), None),
        ["play", name, url, file, code] => play(name, url, Some(file), Some(code)),
        ["tone", name, volume] => volume
            .parse()
            .map_err(Into::into)
            .and_then(|volume| tone(name, volume)),
        _ => Err(
            "list | screen NAME | pair NAME FILE | play NAME URL [FILE [CODE]] | tone NAME VOLUME"
                .into(),
        ),
    };
    if let Err(err) = done {
        eprintln!("{err}");
        std::process::exit(1);
    }
}

fn sender() -> Sender {
    Sender::new("Plays")
}

fn list() -> Result<()> {
    let (_browser, mut found) = Browser::start()?;
    thread::sleep(Duration::from_secs(4));
    let mut devices = Devices::default();
    while let Ok(news) = found.try_recv() {
        devices.take(news);
    }
    for device in devices.iter() {
        println!(
            "{:?} ({}) at {:?}: video {}, sound {}, AirPlay 2 {}, pairing {:?}",
            device.name,
            device.model,
            device.addresses,
            device.shows_video(),
            device.plays_audio(),
            device.airplay2(),
            device.pairing()
        );
    }
    Ok(())
}

fn screen(name: &str) -> Result<()> {
    let device = find(name)?;
    println!("{:?}", Screen::ask(&device));
    Ok(())
}

/// The receiver called `name`, waited for up to five seconds.
fn find(name: &str) -> Result<Device> {
    let (_browser, mut found) = Browser::start()?;
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut devices = Devices::default();
    while Instant::now() < deadline {
        while let Ok(news) = found.try_recv() {
            devices.take(news);
        }
        if let Some(device) = devices.iter().find(|device| device.name == name) {
            return Ok(device.clone());
        }
        thread::sleep(Duration::from_millis(100));
    }
    Err(format!("no receiver called {name:?}").into())
}

fn pair(name: &str, file: &str) -> Result<()> {
    let device = find(name)?;
    let credentials = if device.pairing() == Pairing::Password {
        let pairing = PasswordPairing::start(&device)?;
        println!("The password for {name}:");
        pairing.finish(&hidden_line()?)?
    } else {
        let pairing = PinPairing::start(&device)?;
        println!("The PIN {name} shows:");
        let mut pin = String::new();
        std::io::stdin().lock().read_line(&mut pin)?;
        pairing.finish(pin.trim())?
    };
    let mut kept = std::fs::OpenOptions::new();
    kept.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut kept, 0o600);
    std::io::Write::write_all(&mut kept.open(file)?, credentials.to_text().as_bytes())?;
    println!("paired; kept in {file}");
    Ok(())
}

/// A line typed at the terminal, not shown as it's typed.
fn hidden_line() -> Result<String> {
    let stty = |arg| std::process::Command::new("stty").arg(arg).status();
    stty("-echo")?;
    let mut line = String::new();
    let read = std::io::stdin().lock().read_line(&mut line);
    stty("echo")?;
    println!();
    read?;
    Ok(line.trim_end_matches(['\r', '\n']).to_owned())
}

fn play(name: &str, url: &str, file: Option<&str>, code: Option<&str>) -> Result<()> {
    let device = find(name)?;
    let credentials = file
        .map(|file| -> Result<Credentials> {
            let text = std::fs::read_to_string(file)?;
            let credentials = Credentials::from_text(&text).ok_or("not what pairing leaves")?;
            Ok(match code {
                Some(code) => credentials.with_code(code),
                None => credentials,
            })
        })
        .transpose()?;
    let (mut session, mut events) =
        VideoSession::connect(&device, credentials.as_ref(), &sender())?;
    session.play(url, 0.0, None, true)?;
    let deadline = Instant::now() + Duration::from_secs(120);
    while Instant::now() < deadline {
        thread::sleep(Duration::from_secs(1));
        if let Ok(event) = events.try_recv() {
            println!("{event:?}");
            break;
        }
        let info = session.playback_info()?;
        println!("{info:?}");
        if info.state == PlaybackState::Ended {
            break;
        }
    }
    session.stop();
    Ok(())
}

fn tone(name: &str, volume: f32) -> Result<()> {
    let (mut stream, _events) = AudioStream::connect(&find(name)?, None, &sender())?;
    let before = stream.volume()?;
    stream.set_volume(volume, false)?;
    let rate = stream.format().rate();
    println!(
        "volume {before} → {volume}; in {}; heard {:?} after it's sent",
        stream.format(),
        stream.latency()
    );
    let tone: Vec<f32> = (0..2 * rate)
        .flat_map(|i| {
            let phase = i as f32 * 440.0 * std::f32::consts::TAU / rate as f32;
            let sample = 0.05 * phase.sin();
            [sample, sample]
        })
        .collect();
    // Silence after it, till all of it is heard: only a write sends the
    // speaker again what it lost.
    let rest = stream.latency() + Duration::from_millis(500);
    let silence = vec![0.0; (rest.as_secs_f64() * f64::from(rate)) as usize * 2];
    for chunk in tone.chunks(1024).chain(silence.chunks(1024)) {
        stream.write(chunk)?;
    }
    stream.set_volume(before, false)?;
    stream.stop();
    Ok(())
}
