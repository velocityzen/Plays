//! The connection to a server, which carries MOO messages over a WebSocket.
//!
//! One thread has the connection. It never waits in a read or in a write, but
//! in a [`Poller`]. A server that takes too long to accept a message is gone,
//! because a partly sent frame cannot be continued.

use std::io;
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use network::duplex::{Connection, Outbox, Poller};
use network::http::Deadline;

use crate::moo::Message;
use crate::websocket::{self, End, Frames, Incoming, Outgoing};

/// How long the server has to take the connection.
const CONNECT: Duration = Duration::from_secs(3);
/// How long the handshake may take.
const HANDSHAKE: Duration = Duration::from_secs(10);
/// How long the server has to take a message.
pub(crate) const WRITE: Duration = Duration::from_secs(10);

/// Where extensions connect.
const PATH: &str = "/api";

/// A connection, for one thread.
pub(crate) struct Channel {
    tcp: Connection,
    end: End,
    frames: Frames,
    /// The frames that the other end has yet to take.
    outbox: Outbox,
}

/// What came of looking for a message.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Came {
    Message(Message),
    /// None is there yet: `poller` ends a wait as more comes.
    Nothing,
    /// The other end closed the connection.
    Closed,
}

impl Channel {
    /// Connect to the server at `address`, for `poller` to watch.
    pub(crate) fn connect(address: SocketAddr, poller: &Poller) -> io::Result<Self> {
        let stream = TcpStream::connect_timeout(&address, CONNECT)?;
        let host = address.to_string();
        Self::over(stream, poller, End::Client, |stream| {
            websocket::connect(stream, &host, PATH)
        })
    }

    /// Take what connected over `stream`, for `poller` to watch.
    #[cfg(any(test, feature = "fake"))]
    pub(crate) fn accept(stream: TcpStream, poller: &Poller) -> io::Result<Self> {
        Self::over(stream, poller, End::Server, |stream| {
            websocket::accept(stream)
        })
    }

    fn over(
        stream: TcpStream,
        poller: &Poller,
        end: End,
        shake: impl FnOnce(Deadline<&TcpStream>) -> io::Result<Frames>,
    ) -> io::Result<Self> {
        stream.set_nodelay(true)?;
        let frames = shake(Deadline::new(&stream, HANDSHAKE))?;
        Ok(Self {
            tcp: poller.watch(stream)?,
            end,
            frames,
            outbox: Outbox::new(WRITE),
        })
    }

    /// Have `message` sent, behind those before it, as it's flushed.
    pub(crate) fn send(&mut self, message: &Message) {
        self.write(Outgoing::Message(&message.bytes()));
    }

    pub(crate) fn write(&mut self, what: Outgoing<'_>) {
        self.outbox.push(websocket::frame(self.end, what));
    }

    /// Send what waits to be, for as long as the other end takes it at
    /// `now`: whether all of it is sent.
    pub(crate) fn flush(&mut self, now: Instant) -> io::Result<bool> {
        self.outbox.flush(&mut self.tcp, now)?;
        Ok(self.outbox.is_empty())
    }

    /// When the other end is to have taken what's being sent.
    pub(crate) fn deadline(&self) -> Option<Instant> {
        self.outbox.deadline()
    }

    /// What the other end says next, at `now`, with what waits sent first.
    /// It reads nothing while the other end takes nothing, as what it reads
    /// is to be answered.
    pub(crate) fn next(&mut self, now: Instant) -> io::Result<Came> {
        while self.flush(now)? {
            let incoming = match self.frames.next(&mut self.tcp) {
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => return Ok(Came::Nothing),
                incoming => incoming?,
            };
            match incoming {
                None => return Ok(Came::Closed),
                Some(Incoming::Close) => {
                    self.write(Outgoing::Close);
                    self.flush(now)?;
                    return Ok(Came::Closed);
                }
                Some(Incoming::Ping(payload)) => self.write(Outgoing::Pong(&payload)),
                Some(Incoming::Message(message)) => match Message::parse(&message) {
                    Ok(message) => return Ok(Came::Message(message)),
                    Err(why) => log::debug!("roon: ignoring {why}"),
                },
            }
        }
        Ok(Came::Nothing)
    }
}

#[cfg(test)]
#[path = "tests/channel.rs"]
mod tests;
