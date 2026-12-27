//! Screens for tests, whose modes change as real ones do.

use std::collections::BTreeMap;
use std::sync::Arc;

use gpui::App;
use parking_lot::Mutex;

use super::fitting::{Mode, Modes};
use super::matching::{AllChanged, Matching, System};
use super::{Named, RefreshRates, Work};
use crate::screens::Screen;

/// Screens that a test connects. A copy shows and changes the same screens.
#[derive(Clone, Default)]
pub struct Fake(Arc<Mutex<Screens>>);

#[derive(Default)]
struct Screens {
    screens: BTreeMap<String, Modes>,
    refused: BTreeMap<String, Vec<f64>>,
    tries: usize,
    sets: usize,
    kept: AllChanged,
    /// Whether something was kept at each change.
    kept_at_set: Vec<bool>,
}

impl Fake {
    pub fn possible_here() -> Option<bool> {
        Some(true)
    }

    pub fn ask_possible() -> bool {
        true
    }

    pub fn connect(&self, screen: &str, modes: Modes) {
        self.0.lock().screens.insert(screen.to_owned(), modes);
    }

    /// Connects a screen with modes of these `rates`, refreshing at the first.
    pub fn connect_at(&self, screen: &str, rates: &[f64]) {
        let all: Vec<Mode> = (0..)
            .zip(rates)
            .map(|(id, &rate)| Mode { id, rate })
            .collect();
        self.connect(screen, Modes { now: all[0], all });
    }

    pub fn disconnect(&self, screen: &str) {
        self.0.lock().screens.remove(screen);
    }

    /// Changes the rate as someone does in the settings of the system.
    pub fn pick(&self, screen: &str, rate: f64) {
        let mut screens = self.0.lock();
        let modes = screens.screens.get_mut(screen).unwrap();
        modes.now = *modes.all.iter().find(|mode| mode.rate == rate).unwrap();
    }

    /// Has the screen refuse a rate from now on.
    pub fn refuse(&self, screen: &str, rate: f64) {
        let mut screens = self.0.lock();
        let refused = screens.refused.entry(screen.to_owned()).or_default();
        refused.push(rate);
    }

    /// Has the screen take each of its rates again.
    pub fn accept(&self, screen: &str) {
        self.0.lock().refused.remove(screen);
    }

    pub fn rate(&self, screen: &str) -> f64 {
        self.0.lock().screens[screen].now.rate
    }

    /// How often a mode was set, refused ones left out.
    pub fn sets(&self) -> usize {
        self.0.lock().sets
    }

    /// How often a mode was set or refused.
    pub fn tries(&self) -> usize {
        self.0.lock().tries
    }

    pub fn kept(&self) -> AllChanged {
        self.0.lock().kept.clone()
    }

    pub fn kept_at_set(&self) -> Vec<bool> {
        self.0.lock().kept_at_set.clone()
    }
}

impl System for Fake {
    fn modes(&mut self, screen: &str) -> Option<Modes> {
        self.0.lock().screens.get(screen).cloned()
    }

    fn set(&mut self, screen: &str, mode: Mode) -> Result<(), String> {
        let mut screens = self.0.lock();
        screens.tries += 1;
        let refused = screens.refused.get(screen);
        if refused.is_some_and(|refused| refused.contains(&mode.rate)) {
            return Err("refused".into());
        }
        let kept = !screens.kept.is_empty();
        screens.kept_at_set.push(kept);
        screens.sets += 1;
        let modes = screens.screens.get_mut(screen).ok_or("gone")?;
        modes.now = mode;
        Ok(())
    }

    fn keep(&mut self, changed: &AllChanged) {
        self.0.lock().kept.clone_from(changed);
    }
}

impl Named for Fake {
    /// The id that gpui has.
    fn name(&mut self, screen: &Screen) -> Option<String> {
        Some(screen.id.to_string())
    }
}

/// Has the app change the screens of the returned `Fake`, and none of the
/// computer's. Each one's name is its id in gpui.
pub fn screens(cx: &mut App) -> Fake {
    let fake = Fake::default();
    let mut matching = Matching::<Fake>::default();
    matching.system = fake.clone();
    cx.set_global(RefreshRates {
        shown: Vec::new(),
        work: Work::Rests(Box::new(matching)),
    });
    fake
}

/// Has the refresh rate of screens change here, or not.
pub fn set_possible(possible: bool, cx: &mut App) {
    cx.set_global(super::Possible(possible));
}
