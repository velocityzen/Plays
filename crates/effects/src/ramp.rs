//! A value that goes to its next one in even steps, so that the sound doesn't
//! click where it changes.

/// A value on its way to another.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Ramp {
    value: f32,
    target: f32,
    step: f32,
    /// Steps until it's there.
    left: usize,
}

impl Ramp {
    pub(crate) fn new(value: f32) -> Self {
        Self {
            value,
            target: value,
            step: 0.0,
            left: 0,
        }
    }

    /// Go to `target` in `steps`, from where it is now, or at once in none. On
    /// its way there already, it goes on as it was.
    pub(crate) fn go_to(&mut self, target: f32, steps: usize) {
        if steps == 0 {
            *self = Self::new(target);
            return;
        }
        if target == self.target {
            return;
        }
        self.target = target;
        self.step = (target - self.value) / steps as f32;
        self.left = steps;
    }

    /// The value a step on.
    pub(crate) fn next(&mut self) -> f32 {
        match self.left {
            0 => {}
            // Exactly there, however the steps added up.
            1 => {
                self.value = self.target;
                self.left = 0;
            }
            _ => {
                self.value += self.step;
                self.left -= 1;
            }
        }
        self.value
    }

    /// Where it goes.
    pub(crate) fn target(&self) -> f32 {
        self.target
    }

    /// Whether it's there.
    pub(crate) fn is_settled(&self) -> bool {
        self.left == 0
    }
}

#[cfg(test)]
#[path = "tests/ramp.rs"]
mod tests;
