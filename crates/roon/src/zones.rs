//! The zones of a server.
//!
//! A zone plays one thing at a time, on one output or on a group of outputs.
//! Each output has its own volume.

use std::collections::BTreeMap;

use serde_json::Value;

/// The most zones kept: more than any house has.
const MAX_ZONES: usize = 256;

/// One output, or a group of outputs that play the same thing.
#[derive(Clone, PartialEq, Debug)]
pub struct Zone {
    /// The id of the zone. It changes when the user groups the outputs in a
    /// different way.
    pub id: String,
    /// The name of the zone.
    pub name: String,
    /// The outputs in the zone.
    pub outputs: Vec<Output>,
}

/// A device that plays sound, such as an amplifier, a speaker or a computer.
#[derive(Clone, PartialEq, Debug)]
pub struct Output {
    /// The id of the output.
    pub id: String,
    /// The name of the output.
    pub name: String,
    /// The volume, or `None` if Roon cannot control it.
    pub volume: Option<Volume>,
}

/// The volume of an output.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Volume {
    /// The current value and its limits. It is `None` for a device that has
    /// only buttons for louder and quieter, because Roon does not know its
    /// volume.
    pub scale: Option<Scale>,
    /// Whether the output is muted.
    pub muted: bool,
}

/// A volume and its limits, in steps or in decibels.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Scale {
    /// The current volume.
    pub value: f64,
    /// The lowest volume.
    pub min: f64,
    /// The highest volume that is allowed. The user can set this lower in Roon
    /// than the device permits.
    pub max: f64,
    /// The difference between two neighboring values.
    pub step: f64,
}

impl Scale {
    /// Returns the volume as a number from 0.0 (the lowest) to 1.0 (the
    /// highest that is allowed).
    pub fn level(&self) -> f32 {
        ((self.value - self.min) / (self.max - self.min)).clamp(0.0, 1.0) as f32
    }

    /// Converts a number from 0.0 to 1.0 into a value on this scale, rounded
    /// to the nearest step.
    pub fn value_at(&self, level: f32) -> f64 {
        let up = f64::from(level.clamp(0.0, 1.0)) * (self.max - self.min);
        let up = if self.step > 0.0 {
            (up / self.step).round() * self.step
        } else {
            up
        };
        (self.min + up).min(self.max)
    }

    fn read(volume: &Value) -> Option<Self> {
        let number = |name: &str| volume[name].as_f64().filter(|number| number.is_finite());
        let min = [number("min"), number("hard_limit_min")];
        let max = [
            number("max"),
            number("hard_limit_max"),
            number("soft_limit"),
        ];
        let scale = Self {
            value: number("value")?,
            min: min.into_iter().flatten().reduce(f64::max)?,
            max: max.into_iter().flatten().reduce(f64::min)?,
            step: number("step").unwrap_or_default(),
        };
        (scale.max > scale.min).then_some(scale)
    }
}

impl Output {
    fn read(output: &Value) -> Option<Self> {
        let volume = &output["volume"];
        Some(Self {
            id: text(output, "output_id")?.to_owned(),
            name: network::shown_name(text(output, "display_name")?),
            volume: volume.is_object().then(|| Volume {
                scale: Scale::read(volume),
                muted: volume["is_muted"] == true,
            }),
        })
    }
}

impl Zone {
    fn read(zone: &Value) -> Option<Self> {
        Some(Self {
            id: text(zone, "zone_id")?.to_owned(),
            name: network::shown_name(text(zone, "display_name")?),
            outputs: list(&zone["outputs"]).filter_map(Output::read).collect(),
        })
    }
}

fn text<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    value[name].as_str().filter(|text| !text.is_empty())
}

fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

/// The zones there are now, by id.
#[derive(Default, Debug)]
pub(crate) struct Zones(BTreeMap<String, Zone>);

impl Zones {
    /// Take in what the server `said` of them: all there are where `anew`,
    /// else what changed. Whether it said any of them.
    pub(crate) fn take(&mut self, said: &Value, anew: bool) -> bool {
        let mut changed = anew;
        if anew {
            self.0.clear();
        }
        for id in list(&said["zones_removed"]).filter_map(Value::as_str) {
            changed |= self.0.remove(id).is_some();
        }
        let zones = ["zones", "zones_added", "zones_changed"]
            .iter()
            .flat_map(|name| list(&said[*name]))
            .filter_map(Zone::read);
        for zone in zones {
            if self.0.len() < MAX_ZONES || self.0.contains_key(&zone.id) {
                self.0.insert(zone.id.clone(), zone);
                changed = true;
            }
        }
        changed
    }

    pub(crate) fn get(&self, id: &str) -> Option<&Zone> {
        self.0.get(id)
    }

    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }

    /// Each, by name.
    pub(crate) fn all(&self) -> Vec<Zone> {
        let mut zones: Vec<Zone> = self.0.values().cloned().collect();
        zones.sort_by_cached_key(|zone| (zone.name.to_lowercase(), zone.id.clone()));
        zones
    }
}

#[cfg(test)]
#[path = "tests/zones_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/zones.rs"]
mod tests;
