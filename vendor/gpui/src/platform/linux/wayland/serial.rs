use collections::HashMap;

#[derive(Debug, Hash, PartialEq, Eq)]
pub(crate) enum SerialKind {
    DataDevice,
    InputMethod,
    MouseEnter,
    MousePress,
    KeyPress,
}

#[derive(Debug)]
struct SerialData {
    serial: u32,
}

impl SerialData {
    fn new(value: u32) -> Self {
        Self { serial: value }
    }
}

#[derive(Debug)]
/// Helper for tracking of different serial kinds.
pub(crate) struct SerialTracker {
    serials: HashMap<SerialKind, SerialData>,
}

impl SerialTracker {
    pub fn new() -> Self {
        Self {
            serials: HashMap::default(),
        }
    }

    pub fn update(&mut self, kind: SerialKind, value: u32) {
        self.serials.insert(kind, SerialData::new(value));
    }

    /// Returns the latest tracked serial of the provided [`SerialKind`]
    ///
    /// Will return 0 if not tracked.
    pub fn get(&self, kind: SerialKind) -> u32 {
        self.serials
            .get(&kind)
            .map(|serial_data| serial_data.serial)
            .unwrap_or(0)
    }

    /// Plays: the serial of the last press of a key or of a mouse button, or 0
    /// if there was none. A compositor doesn't take a selection with a serial
    /// from before the one it has.
    pub fn last_press(&self) -> u32 {
        [SerialKind::KeyPress, SerialKind::MousePress]
            .iter()
            .filter_map(|kind| self.serials.get(kind))
            .map(|data| data.serial)
            // After the highest number, the compositor counts from 0 again.
            .reduce(|a, b| if b.wrapping_sub(a) < 1 << 31 { b } else { a })
            .unwrap_or(0)
    }
}

#[cfg(test)]
#[path = "tests/serial.rs"]
mod tests;
