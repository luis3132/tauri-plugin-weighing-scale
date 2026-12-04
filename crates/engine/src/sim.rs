//! A simulated scale: answers like the real one would, using the driver's `simulation`.
//! Used by the tests, the CI and the simulator app. **Not for production.**

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::bytes;
use crate::driver::{Driver, ReadingMode, SimAction, Simulation, When};
use crate::parse::round;
use crate::session::Port;

/// What the scale shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScaleState {
    /// Shown weight (net when there is a tare), in kg. Negative below zero.
    pub weight_kg: f64,
    pub stable: bool,
    pub overload: bool,
    pub zero: bool,
    pub net: bool,
}

impl ScaleState {
    /// The state a scale shows for a load: rounded to its divisions, with tare, overload and zero.
    pub fn measure(sim: &Simulation, gross_kg: f64, tare_kg: f64, stable: bool) -> ScaleState {
        let shown = quantize(sim, gross_kg - tare_kg);
        ScaleState {
            weight_kg: shown,
            stable,
            overload: gross_kg > sim.capacity_kg,
            zero: shown == 0.0,
            net: tare_kg != 0.0,
        }
    }
}

/// Rounds to the division that applies to the weight.
pub fn quantize(sim: &Simulation, kg: f64) -> f64 {
    let step = sim
        .divisions
        .iter()
        .find(|d| d.up_to_kg.is_none_or(|up| kg.abs() <= up))
        .or(sim.divisions.last())
        .map_or(0.001, |d| d.step_kg);
    let decimals = decimals_of(step);
    round((kg / step).round() * step, decimals)
}

fn decimals_of(step: f64) -> u32 {
    (0..=6)
        .find(|d| (step * 10f64.powi(*d as i32)).fract().abs() < 1e-9)
        .unwrap_or(6)
}

fn fits(w: &When, s: &ScaleState) -> bool {
    let ok = |want: Option<bool>, have: bool| want.is_none_or(|v| v == have);
    ok(w.stable, s.stable)
        && ok(w.overload, s.overload)
        && ok(w.negative, s.weight_kg < 0.0)
        && ok(w.zero, s.zero)
        && ok(w.net, s.net)
}

impl Driver {
    /// The frame the scale sends for this state, or `None` if it stays silent.
    pub fn simulate(&self, state: &ScaleState) -> Option<Vec<u8>> {
        self.simulate_detailed(state).map(|(frame, _)| frame)
    }

    /// Like [`Driver::simulate`], also saying whether the driver can read that answer.
    pub fn simulate_detailed(&self, state: &ScaleState) -> Option<(Vec<u8>, bool)> {
        self.sim_responses
            .iter()
            .find(|(w, _, _)| fits(w, state))
            .map(|(_, t, readable)| (t.render(state), *readable))
    }
}

/// The scale side of a conversation.
#[derive(Debug, Default, Clone)]
pub struct Simulator {
    inbox: Vec<u8>,
}

impl Simulator {
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes the bytes the host sent and returns the scale's answer (maybe empty).
    pub fn receive(&mut self, driver: &Driver, data: &[u8], state: &ScaleState) -> Vec<u8> {
        self.receive_detailed(driver, data, state).0
    }

    /// Like [`Simulator::receive`], also returning what the command asks the scale to do
    /// (tare, zero). The caller applies it to its state.
    pub fn receive_detailed(
        &mut self,
        driver: &Driver,
        data: &[u8],
        state: &ScaleState,
    ) -> (Vec<u8>, Option<SimAction>) {
        self.inbox.extend_from_slice(data);
        let Some(sim) = &driver.def.simulation else {
            return (Vec::new(), None);
        };
        let mut action = None;
        let mut out = Vec::new();
        let hit = sim
            .replies
            .iter()
            .filter(|r| bytes::from_text(&r.on).is_ok_and(|on| self.inbox.ends_with(&on)))
            .max_by_key(|r| r.on.len());
        if let Some(reply) = hit {
            if let Some(send) = &reply.send {
                out.extend(bytes::from_text(send).unwrap_or_default());
            }
            if reply.reading {
                out.extend(driver.simulate(state).unwrap_or_default());
            }
            action = reply.action;
            self.inbox.clear();
        } else if self.inbox.len() > 64 {
            let cut = self.inbox.len() - 64;
            self.inbox.drain(..cut);
        }
        (out, action)
    }
}

/// A [`Port`] with a simulated scale behind it, for tests. Reads never wait: when there is
/// nothing to read they return 0 (as a real port would after its timeout). A continuous
/// scale sends one frame per read.
pub struct SimulatedPort {
    pub driver: Arc<Driver>,
    pub state: ScaleState,
    pub sim: Simulator,
    outbox: VecDeque<u8>,
    /// Everything the host wrote.
    pub written: Vec<u8>,
    /// Bytes delivered before the first frame (to test resynchronisation).
    pub noise: Vec<u8>,
    /// A continuous scale stops after this many frames, so a wrong driver can't listen forever.
    pub frames_left: usize,
}

impl SimulatedPort {
    pub fn new(driver: Arc<Driver>, state: ScaleState) -> Self {
        SimulatedPort {
            driver,
            state,
            sim: Simulator::new(),
            outbox: VecDeque::new(),
            written: Vec::new(),
            noise: Vec::new(),
            frames_left: 20,
        }
    }
}

impl Port for SimulatedPort {
    fn write_all(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.written.extend_from_slice(data);
        let answer = self.sim.receive(&self.driver, data, &self.state);
        self.outbox.extend(answer);
        Ok(())
    }

    fn read(&mut self, buf: &mut [u8], _timeout: Duration) -> std::io::Result<usize> {
        if !self.noise.is_empty() {
            self.outbox.extend(self.noise.drain(..));
        }
        if self.outbox.is_empty()
            && self.frames_left > 0
            && matches!(self.driver.def.reading, ReadingMode::Continuous { .. })
            && let Some(frame) = self.driver.simulate(&self.state)
        {
            self.frames_left -= 1;
            self.outbox.extend(frame);
        }
        let n = buf.len().min(self.outbox.len());
        for (slot, b) in buf.iter_mut().zip(self.outbox.drain(..n)) {
            *slot = b;
        }
        Ok(n)
    }
}
