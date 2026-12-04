//! A simulated weighing scale on a virtual serial port. Test tool, not production code.
//!
//! The window draws the scale and runs the physics; it tells this side the load the load cell
//! measures and whether it is steady. This side turns that into what the scale shows (divisions,
//! tare, zero, overload) and answers the host through the port with the chosen driver.

mod link;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use weighing_scale_engine::{
    Driver, DriverDef, ReadingMode, ScaleState, SimAction, Simulation, Simulator, bytes, quantize,
};

use link::Link;

include!(concat!(env!("OUT_DIR"), "/drivers.rs"));

struct Core {
    drivers: BTreeMap<String, Arc<Driver>>,
    driver: Arc<Driver>,
    /// What the load cell measures, in kg (from the physics; it moves while the plate bounces).
    gross_kg: f64,
    /// Set by «Zero».
    zero_kg: f64,
    /// Set by «Tare».
    tare_kg: f64,
    stable: bool,
}

impl Core {
    fn sim(&self) -> &Simulation {
        self.driver
            .def
            .simulation
            .as_ref()
            .expect("drivers without simulation are not loaded")
    }

    fn state(&self) -> ScaleState {
        ScaleState::measure(
            self.sim(),
            self.gross_kg - self.zero_kg,
            self.tare_kg,
            self.stable,
        )
    }

    fn tare(&mut self) {
        let net = quantize(self.sim(), self.gross_kg - self.zero_kg);
        // Tare with an empty plate clears the tare, as on a real scale.
        self.tare_kg = if net > 0.0 { net } else { 0.0 };
    }

    fn zero(&mut self) -> Result<(), String> {
        let limit = self.sim().capacity_kg * 0.04;
        if (self.gross_kg - self.zero_kg).abs() > limit {
            return Err(format!("Zero only works near zero (±{limit} kg); use Tare"));
        }
        self.zero_kg = self.gross_kg;
        self.tare_kg = 0.0;
        Ok(())
    }

    fn apply(&mut self, action: SimAction) {
        match action {
            SimAction::Tare => self.tare(),
            SimAction::Zero => {
                let _ = self.zero();
            }
        }
    }

    fn snapshot(&self) -> Snapshot {
        let state = self.state();
        let sim = self.sim();
        let step = sim
            .divisions
            .iter()
            .find(|d| d.up_to_kg.is_none_or(|up| state.weight_kg.abs() <= up))
            .or(sim.divisions.last())
            .map_or(0.001, |d| d.step_kg);
        Snapshot {
            driver_id: self.driver.id().to_string(),
            state,
            gross_kg: self.gross_kg,
            tare_kg: self.tare_kg,
            zero_kg: self.zero_kg,
            step_kg: step,
            decimals: (0..=4)
                .find(|d| (step * 10f64.powi(*d)).fract().abs() < 1e-9)
                .unwrap_or(3) as u32,
        }
    }
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    driver_id: String,
    state: ScaleState,
    gross_kg: f64,
    tare_kg: f64,
    zero_kg: f64,
    /// Division at the shown weight.
    step_kg: f64,
    decimals: u32,
}

#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
struct LinkInfo {
    /// `pty` or `com`.
    kind: &'static str,
    /// What the host opens (Linux/macOS: `/dev/pts/4`).
    path: Option<String>,
    /// A path that stays the same between runs (`/tmp/weighing-scale-simulator`).
    alias: Option<String>,
    error: Option<String>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Traffic {
    /// `in`: from the host to the scale. `out`: from the scale to the host.
    dir: &'static str,
    text: String,
    hex: String,
}

struct AppState {
    core: Arc<Mutex<Core>>,
    /// Raised when the driver changes, so the port thread starts a fresh conversation.
    generation: Arc<AtomicU64>,
    link: Mutex<LinkInfo>,
    stop: Mutex<Option<Arc<AtomicBool>>>,
}

fn start_link(app: &AppHandle, state: &AppState, mut link: Box<dyn Link>) {
    if let Some(old) = state.stop.lock().unwrap().take() {
        old.store(true, Ordering::SeqCst);
    }
    let stop = Arc::new(AtomicBool::new(false));
    *state.stop.lock().unwrap() = Some(stop.clone());
    let core = state.core.clone();
    let generation = state.generation.clone();
    let app = app.clone();
    std::thread::spawn(move || {
        let mut sim = Simulator::new();
        let mut seen = generation.load(Ordering::SeqCst);
        let mut next = Instant::now();
        let mut buf = [0u8; 256];
        while !stop.load(Ordering::SeqCst) {
            let g = generation.load(Ordering::SeqCst);
            if g != seen {
                seen = g;
                sim = Simulator::new();
            }
            match link.read(&mut buf, 10) {
                Ok(0) => {}
                Ok(n) => {
                    let data = &buf[..n];
                    traffic(&app, "in", data);
                    let (answer, changed) = {
                        let mut c = core.lock().unwrap();
                        let driver = c.driver.clone();
                        let (answer, action) = sim.receive_detailed(&driver, data, &c.state());
                        if let Some(a) = action {
                            c.apply(a);
                        }
                        (answer, action.map(|_| c.snapshot()))
                    };
                    if !answer.is_empty() && link.write_all(&answer).is_ok() {
                        traffic(&app, "out", &answer);
                    }
                    if let Some(snapshot) = changed {
                        let _ = app.emit("sim://state", snapshot);
                    }
                }
                Err(e) => {
                    let _ = app.emit("sim://error", e.to_string());
                    std::thread::sleep(Duration::from_millis(500));
                }
            }
            let (frame, interval) = {
                let c = core.lock().unwrap();
                match c.driver.def.reading {
                    ReadingMode::Continuous { .. } if Instant::now() >= next => (
                        c.driver.simulate(&c.state()),
                        c.sim().interval_ms.unwrap_or(100),
                    ),
                    _ => (None, 0),
                }
            };
            if interval > 0 {
                next = Instant::now() + Duration::from_millis(interval);
            }
            if let Some(frame) = frame
                && link.write_all(&frame).is_ok()
            {
                traffic(&app, "out", &frame);
            }
        }
    });
}

fn traffic(app: &AppHandle, dir: &'static str, data: &[u8]) {
    let _ = app.emit(
        "sim://traffic",
        Traffic {
            dir,
            text: bytes::show(data),
            hex: bytes::hex(data),
        },
    );
}

#[tauri::command]
fn drivers(state: State<AppState>) -> Vec<DriverDef> {
    state
        .core
        .lock()
        .unwrap()
        .drivers
        .values()
        .map(|d| d.def.clone())
        .collect()
}

#[tauri::command]
fn current(state: State<AppState>) -> Snapshot {
    state.core.lock().unwrap().snapshot()
}

#[tauri::command]
fn select_driver(state: State<AppState>, id: String) -> Result<Snapshot, String> {
    let mut c = state.core.lock().unwrap();
    let d = c
        .drivers
        .get(&id)
        .cloned()
        .ok_or_else(|| format!("no driver `{id}`"))?;
    c.driver = d;
    c.zero_kg = 0.0;
    c.tare_kg = 0.0;
    state.generation.fetch_add(1, Ordering::SeqCst);
    Ok(c.snapshot())
}

/// Loads a driver from its JSON (to try one before contributing it) and selects it.
#[tauri::command]
fn load_driver(state: State<AppState>, json: String) -> Result<Snapshot, String> {
    let d = Driver::from_json(&json).map_err(|e| e.to_string())?;
    if d.def.simulation.is_none() {
        return Err(format!("driver `{}` has no `simulation` section", d.id()));
    }
    let id = d.id().to_string();
    state
        .core
        .lock()
        .unwrap()
        .drivers
        .insert(id.clone(), Arc::new(d));
    select_driver(state, id)
}

/// The window's physics reports the load cell: the gross load and whether it is steady.
#[tauri::command]
fn set_load(state: State<AppState>, gross_kg: f64, stable: bool) -> Snapshot {
    let mut c = state.core.lock().unwrap();
    c.gross_kg = gross_kg;
    c.stable = stable;
    c.snapshot()
}

#[tauri::command]
fn tare(state: State<AppState>) -> Snapshot {
    let mut c = state.core.lock().unwrap();
    c.tare();
    c.snapshot()
}

#[tauri::command]
fn zero(state: State<AppState>) -> Result<Snapshot, String> {
    let mut c = state.core.lock().unwrap();
    c.zero()?;
    Ok(c.snapshot())
}

#[tauri::command]
fn link_info(state: State<AppState>) -> LinkInfo {
    state.link.lock().unwrap().clone()
}

/// Windows: the COM ports, to pick one end of a com0com pair.
#[tauri::command]
fn com_ports() -> Vec<String> {
    #[cfg(windows)]
    return link::ComPort::list();
    #[cfg(not(windows))]
    Vec::new()
}

#[tauri::command]
#[allow(unused_variables)]
fn open_com(app: AppHandle, state: State<AppState>, name: String) -> Result<LinkInfo, String> {
    #[cfg(windows)]
    {
        let port = link::ComPort::open(&name).map_err(|e| e.to_string())?;
        let info = LinkInfo {
            kind: "com",
            path: Some(port.host_path()),
            alias: None,
            error: None,
        };
        start_link(&app, &state, Box::new(port));
        *state.link.lock().unwrap() = info.clone();
        Ok(info)
    }
    #[cfg(not(windows))]
    Err("Only on Windows: here the simulator opens a pseudo-terminal on its own".into())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mut loaded = BTreeMap::new();
    for json in DRIVERS {
        match Driver::from_json(json) {
            Ok(d) if d.def.simulation.is_some() => {
                loaded.insert(d.id().to_string(), Arc::new(d));
            }
            Ok(d) => eprintln!("{} has no simulation; left out", d.id()),
            Err(e) => eprintln!("driver left out: {e}"),
        }
    }
    let first = loaded
        .values()
        .next()
        .cloned()
        .expect("at least one driver with a simulation");
    let core = Core {
        drivers: loaded,
        driver: first,
        gross_kg: 0.0,
        zero_kg: 0.0,
        tare_kg: 0.0,
        stable: true,
    };

    tauri::Builder::default()
        .manage(AppState {
            core: Arc::new(Mutex::new(core)),
            generation: Arc::new(AtomicU64::new(0)),
            link: Mutex::new(LinkInfo::default()),
            stop: Mutex::new(None),
        })
        .setup(|app| {
            let handle = app.handle().clone();
            let state = app.state::<AppState>();
            #[cfg(unix)]
            {
                let info = match link::Pty::open() {
                    Ok(pty) => {
                        let info = LinkInfo {
                            kind: "pty",
                            path: Some(pty.host_path()),
                            alias: pty.alias(),
                            error: None,
                        };
                        start_link(&handle, &state, Box::new(pty));
                        info
                    }
                    Err(e) => LinkInfo {
                        kind: "pty",
                        error: Some(e.to_string()),
                        ..Default::default()
                    },
                };
                *state.link.lock().unwrap() = info;
            }
            #[cfg(windows)]
            {
                let _ = &handle;
                *state.link.lock().unwrap() = LinkInfo {
                    kind: "com",
                    ..Default::default()
                };
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            drivers,
            current,
            select_driver,
            load_driver,
            set_load,
            tare,
            zero,
            link_info,
            com_ports,
            open_com
        ])
        .build(tauri::generate_context!())
        .expect("error while building the simulator")
        .run(|app, event| {
            // The process ends without dropping the port thread: take the alias down here, so it
            // doesn't keep pointing to a pseudo-terminal another program may get next.
            if let tauri::RunEvent::Exit = event
                && let Some(alias) = app.state::<AppState>().link.lock().unwrap().alias.clone()
            {
                let _ = std::fs::remove_file(alias);
            }
        });
}
