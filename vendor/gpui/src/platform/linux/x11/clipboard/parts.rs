//! Plays: data of the clipboard that is sent in parts, because it is too big
//! for one request to the X server. A picture often is.
//!
//! The receiver takes a part by deleting it from its window, and then gets
//! the next one. An empty part is the last one. ICCCM calls this `INCR`:
//! https://tronche.com/gui/x/icccm/sec-2.html#s-2.7.2

use std::collections::HashMap;

use x11rb::{
    connection::{Connection, RequestConnection},
    protocol::{
        ErrorKind, Event,
        xproto::{
            Atom, ChangeWindowAttributesAux, ConnectionExt as _, EventMask, PropMode, Property,
            Window,
        },
    },
    wrapper::ConnectionExt as _,
};

use super::{ClipboardData, Result, into_unknown};

/// The most bytes that go at once, as in GTK. Each X server takes a request
/// that is a little larger.
const PART: usize = 256 * 1024 - 100;

/// Whether `data` is too big to go at once.
pub(super) fn is_big(data: &ClipboardData, conn: &impl RequestConnection) -> bool {
    data.bytes.len() > part_size(conn)
}

fn part_size(conn: &impl RequestConnection) -> usize {
    // A request has a header of 24 bytes.
    PART.min(conn.maximum_request_bytes().saturating_sub(100))
}

/// The data on its way to other programs, by the window and the property that
/// get it.
#[derive(Default)]
pub(super) struct Parts {
    sending: HashMap<(Window, Atom), Sending>,
}

struct Sending {
    data: ClipboardData,
    sent: usize,
}

impl Parts {
    /// Tells `window` that `data` comes in parts. `incr` is the atom that says
    /// so. The first part goes once the window took this.
    pub(super) fn start(
        &mut self,
        conn: &impl Connection,
        (window, property): (Window, Atom),
        data: ClipboardData,
        incr: Atom,
    ) -> Result<()> {
        // To hear when it takes a part, and when it's gone.
        listen(
            conn,
            window,
            EventMask::PROPERTY_CHANGE | EventMask::STRUCTURE_NOTIFY,
        )?;
        let size = u32::try_from(data.bytes.len()).unwrap_or(u32::MAX);
        conn.change_property32(PropMode::REPLACE, window, property, incr, &[size])
            .map_err(into_unknown)?;
        self.sending
            .insert((window, property), Sending { data, sent: 0 });
        Ok(())
    }

    /// Hears of the windows that get data: one took a part, or is gone.
    /// Returns whether one got its last part now.
    pub(super) fn hear(&mut self, conn: &impl Connection, event: &Event) -> Result<bool> {
        match event {
            Event::PropertyNotify(event) if event.state == Property::DELETE => {
                return self.taken(conn, (event.window, event.atom));
            }
            Event::DestroyNotify(event) => self.forget(event.window),
            // It went before this could listen to it.
            Event::Error(error) if error.error_kind == ErrorKind::Window => {
                self.forget(error.bad_value);
            }
            _ => {}
        }
        Ok(false)
    }

    /// Sends the next part, as `window` took the one before. Returns whether
    /// that was the last one.
    fn taken(
        &mut self,
        conn: &impl Connection,
        (window, property): (Window, Atom),
    ) -> Result<bool> {
        let Some(Sending { data, sent }) = self.sending.get_mut(&(window, property)) else {
            return Ok(false);
        };
        let rest = &data.bytes[*sent..];
        let part = &rest[..rest.len().min(part_size(conn))];
        conn.change_property8(PropMode::REPLACE, window, property, data.format, part)
            .map_err(into_unknown)?;
        *sent += part.len();
        let last = part.is_empty();
        if last {
            self.sending.remove(&(window, property));
            if !self.sending.keys().any(|(other, _)| *other == window) {
                listen(conn, window, EventMask::NO_EVENT)?;
            }
        }
        conn.flush().map_err(into_unknown)?;
        Ok(last)
    }

    /// Lets go of what goes to `window`, which is gone.
    fn forget(&mut self, window: Window) {
        self.sending.retain(|(to, _), _| *to != window);
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.sending.len()
    }
}

fn listen(conn: &impl Connection, window: Window, events: EventMask) -> Result<()> {
    let events = ChangeWindowAttributesAux::new().event_mask(events);
    conn.change_window_attributes(window, &events)
        .map_err(into_unknown)?;
    Ok(())
}

#[cfg(test)]
#[path = "tests/parts.rs"]
mod tests;
