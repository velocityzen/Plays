//! The connection to a server, which carries MOO messages over a WebSocket.
//!
//! One thread reads, and other threads can write. A write that takes too long
//! closes the connection, because a partly sent frame cannot be continued.

use std::io::{self, Write as _};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use network::http::Deadline;
use network::lock;

use crate::moo::Message;
use crate::websocket::{self, End, Frames, Incoming, Outgoing};

/// How long the server has to take the connection.
const CONNECT: Duration = Duration::from_secs(3);
/// How long the handshake may take.
const HANDSHAKE: Duration = Duration::from_secs(10);
/// How long the server has to take a message.
const WRITE: Duration = Duration::from_secs(10);

/// Where extensions connect.
const PATH: &str = "/api";

pub(crate) struct Channel {
    stream: TcpStream,
    end: End,
    /// Held while a frame is written, so none is inside another.
    writing: Mutex<()>,
}

/// What reads what the other end says.
pub(crate) struct Reading {
    channel: Arc<Channel>,
    frames: Frames,
}

impl Channel {
    /// Connect to the server at `address`.
    pub(crate) fn connect(address: SocketAddr) -> io::Result<(Arc<Self>, Reading)> {
        let stream = TcpStream::connect_timeout(&address, CONNECT)?;
        let host = address.to_string();
        Self::over(stream, End::Client, |stream| {
            websocket::connect(stream, &host, PATH)
        })
    }

    /// Take what connected over `stream`.
    #[cfg(any(test, feature = "fake"))]
    pub(crate) fn accept(stream: TcpStream) -> io::Result<(Arc<Self>, Reading)> {
        Self::over(stream, End::Server, |stream| websocket::accept(stream))
    }

    fn over(
        stream: TcpStream,
        end: End,
        shake: impl FnOnce(Deadline<&TcpStream>) -> io::Result<Frames>,
    ) -> io::Result<(Arc<Self>, Reading)> {
        stream.set_nodelay(true)?;
        let frames = shake(Deadline::new(&stream, HANDSHAKE))?;
        // From here on, however long it says nothing: whoever reads it
        // says when that's too long.
        stream.set_read_timeout(None)?;
        let channel = Arc::new(Self {
            stream,
            end,
            writing: Mutex::default(),
        });
        let reading = Reading {
            channel: Arc::clone(&channel),
            frames,
        };
        Ok((channel, reading))
    }

    pub(crate) fn send(&self, message: &Message) -> io::Result<()> {
        self.write(Outgoing::Message(&message.bytes()))
    }

    pub(crate) fn write(&self, what: Outgoing<'_>) -> io::Result<()> {
        let frame = websocket::frame(self.end, what);
        let writing = lock(&self.writing);
        let written = Deadline::new(&self.stream, WRITE).write_all(&frame);
        drop(writing);
        written.inspect_err(|_| self.close())
    }

    /// Close it both ways, which ends its reading.
    pub(crate) fn close(&self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

impl Drop for Channel {
    fn drop(&mut self) {
        self.close();
    }
}

impl Reading {
    /// What the other end says next: `None` once it closed.
    pub(crate) fn next(&mut self) -> io::Result<Option<Message>> {
        loop {
            match self.frames.next(&mut &self.channel.stream)? {
                None | Some(Incoming::Close) => {
                    let _ = self.channel.write(Outgoing::Close);
                    return Ok(None);
                }
                Some(Incoming::Ping(payload)) => self.channel.write(Outgoing::Pong(&payload))?,
                Some(Incoming::Message(message)) => match Message::parse(&message) {
                    Ok(message) => return Ok(Some(message)),
                    Err(why) => log::debug!("roon: ignoring {why}"),
                },
            }
        }
    }
}

#[cfg(test)]
#[path = "tests/channel.rs"]
mod tests;
