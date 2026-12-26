//! A server's zones, as it says them: each plays one thing, on one output
//! or a few grouped, each with a volume of its own.

use std::collections::BTreeMap;

use serde_json::Value;

/// The most zones kept: more than any house has.
const MOST: usize = 256;

/// What plays one thing: an output, or a few grouped.
#[derive(Clone, PartialEq, Debug)]
pub struct Zone {
    /// Its id, another once its outputs are grouped anew.
    pub id: String,
    pub name: String,
    pub outputs: Vec<Output>,
}

/// A device that plays sound: a DAC, a speaker, a computer.
#[derive(Clone, PartialEq, Debug)]
pub struct Output {
    pub id: String,
    pub name: String,
    /// None where Roon can't set it.
    pub volume: Option<Volume>,
}

/// An output's volume, as Roon sets it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Volume {
    /// None for one with a button for louder and one for quieter alone,
    /// which doesn't say where it is.
    pub scale: Option<Scale>,
    pub muted: bool,
}

/// Where a volume is, in steps or in decibels.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Scale {
    pub value: f64,
    pub min: f64,
    /// The loudest it's to go: the user can set less in Roon than the
    /// output has.
    pub max: f64,
    pub step: f64,
}

impl Scale {
    /// Where it is, from 0, its quietest, to 1, the loudest it's to go.
    pub fn level(&self) -> f32 {
        ((self.value - self.min) / (self.max - self.min)).clamp(0.0, 1.0) as f32
    }

    /// Its value at `level`, on a step.
    pub fn at(&self, level: f32) -> f64 {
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
    /// else what changed.
    pub(crate) fn take(&mut self, said: &Value, anew: bool) {
        if anew {
            self.0.clear();
        }
        for id in list(&said["zones_removed"]).filter_map(Value::as_str) {
            self.0.remove(id);
        }
        let zones = ["zones", "zones_added", "zones_changed"]
            .iter()
            .flat_map(|name| list(&said[*name]))
            .filter_map(Zone::read);
        for zone in zones {
            if self.0.len() < MOST || self.0.contains_key(&zone.id) {
                self.0.insert(zone.id.clone(), zone);
            }
        }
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
