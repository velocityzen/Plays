//! By hand, against a real Roon Server on the network:
//!
//! ```text
//! cargo run -p roon --example roon -- list
//! cargo run -p roon --example roon -- play "Living Room" http://…/song.flac
//! cargo run -p roon --example roon -- play "Living Room" http://…/song.flac http://…/next.flac
//! ```
//!
//! The server lists it in Settings, Extensions, for the user to enable; it
//! prints the token it's given then, and is known by it at once with
//! `ROON_TOKEN` set to it. `play` has a zone play the first URL, and go on
//! to the next when given, and says what it does, till it ends or for two
//! minutes; what's typed meanwhile, `pause`, `resume`, `seek SECONDS`,
//! `next URL`, `no-next` or `stop`, it does.

use std::error::Error;
use std::io::BufRead as _;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use roon::{
    Browser, Client, ClientEvent, Event, Extension, Found, Media, Session, Standing, State, Zone,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args.as_slice() {
        ["list"] => list(),
        ["play", zone, url] => play(zone, url, None),
        ["play", zone, url, next] => play(zone, url, Some(next)),
        _ => Err("list | play ZONE URL [NEXT-URL]".into()),
    };
    if let Err(err) = done {
        eprintln!("{err}");
        std::process::exit(1);
    }
}

/// A client of the first server found, once it's enabled, and its zones.
fn client() -> Result<(Client, Vec<Zone>)> {
    let (_browser, mut found) = Browser::start()?;
    let deadline = Instant::now() + Duration::from_secs(5);
    let server = loop {
        if let Ok(Found::Added(server)) = found.try_recv() {
            break server;
        }
        if Instant::now() > deadline {
            return Err("no Roon Server".into());
        }
        thread::sleep(Duration::from_millis(100));
    };
    println!("{} ({}) at {}", server.name, server.version, server.address);
    let extension = Extension {
        id: "com.example.roon-crate".into(),
        name: "Roon crate".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        publisher: "An example".into(),
    };
    let token = std::env::var("ROON_TOKEN").ok();
    let (client, mut events) = Client::start(server, extension, token)?;
    if client.wait_until_enabled(Duration::from_secs(3)).is_err() {
        println!("enable \"Roon crate\" in Roon: Settings, Extensions");
        client.wait_until_enabled(Duration::from_secs(120))?;
    }
    // Told by the time that it's enabled.
    let mut zones = Vec::new();
    while let Ok(event) = events.try_recv() {
        match event {
            ClientEvent::Token(token) => println!("ROON_TOKEN={token}"),
            ClientEvent::Standing(Standing::Enabled(now)) => zones = now,
            ClientEvent::Standing(_) => {}
        }
    }
    Ok((client, zones))
}

fn list() -> Result<()> {
    let (_client, zones) = client()?;
    for zone in zones {
        println!("{:?}", zone.name);
        for output in zone.outputs {
            println!("  {:?}: {:?}", output.name, output.volume);
        }
    }
    Ok(())
}

fn media(url: &str) -> Media {
    Media {
        url: url.to_owned(),
        title: url.rsplit('/').next().unwrap_or(url).to_owned(),
        artist: Some("The roon crate".into()),
        album: None,
        cover: None,
    }
}

/// Do what was typed: whether it's to go on.
fn told(session: &mut Session, line: &str) -> Result<bool> {
    let (what, with) = line.split_once(' ').unwrap_or((line, ""));
    match what {
        "pause" => println!("paused: {}", session.pause()?),
        "resume" => println!("resumed: {}", session.resume()?),
        "seek" => println!("sought: {}", session.seek(with.parse()?)?),
        "next" => println!("next: {:?}", session.set_next(Some(&media(with)))?),
        "no-next" => println!("next: {:?}", session.set_next(None)?),
        "stop" => return Ok(false),
        _ => println!("pause | resume | seek SECONDS | next URL | no-next | stop"),
    }
    Ok(true)
}

fn play(name: &str, url: &str, next: Option<&str>) -> Result<()> {
    let (client, zones) = client()?;
    let zone = (zones.iter().find(|zone| zone.name == name)).ok_or("no zone called that")?;
    let mut session = client.start_session(&zone.id)?;
    let mut last = session.play(&media(url), 0.0)?;
    if let Some(next) = next {
        last = session.set_next(Some(&media(next)))?.unwrap_or(last);
    }
    let (lines, typed) = mpsc::channel();
    thread::spawn(move || {
        for line in std::io::stdin()
            .lock()
            .lines()
            .map_while(std::result::Result::ok)
        {
            if lines.send(line).is_err() {
                return;
            }
        }
    });
    let started = Instant::now();
    'playing: while started.elapsed() < Duration::from_secs(120) {
        match typed.recv_timeout(Duration::from_millis(100)) {
            Ok(line) => {
                if !told(&mut session, line.trim())? {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => thread::sleep(Duration::from_millis(100)),
        }
        while let Some(event) = session.hear() {
            match event {
                Event::Status(now) => {
                    println!(
                        "{:6.2} track {} {:?} at {} of {:?}",
                        started.elapsed().as_secs_f64(),
                        now.track,
                        now.state,
                        now.position,
                        now.length
                    );
                    if now.track >= last && matches!(now.state, State::Ended | State::Failed) {
                        break 'playing;
                    }
                }
                Event::Ended(why) => {
                    println!("ended: {why:?}");
                    break 'playing;
                }
            }
        }
    }
    session.stop();
    Ok(())
}
