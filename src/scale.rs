//! The plugin's state: the drivers, the connected scales and their readers.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::JoinHandle;
use std::time::Duration;

use tauri::{AppHandle, Emitter, Runtime};
use weighing_scale_engine::{Driver, DriverDef, ReadingMode, Session, SessionError};

use crate::models::*;
use crate::transport::{BoxPort, Transport};
use crate::{Error, Result};

include!(concat!(env!("OUT_DIR"), "/builtin_drivers.rs"));

/// Where `update_drivers` downloads the catalog from by default; the signature is at `<url>.sig`.
pub const DEFAULT_CATALOG_URL: &str =
    "https://github.com/luis3132/tauri-plugin-weighing-scale/releases/latest/download/catalog.json";

/// The keys a downloaded catalog must be signed with.
const TRUSTED_KEYS: &str = include_str!("../catalog-keys.txt");

/// Largest catalog or signature accepted.
const MAX_DOWNLOAD: u64 = 4 * 1024 * 1024;

fn download(url: &str) -> Result<Vec<u8>> {
    let fail = |message: String| Error::Download {
        url: url.to_string(),
        message,
    };
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .into();
    agent
        .get(url)
        .call()
        .map_err(|e| fail(e.to_string()))?
        .body_mut()
        .with_config()
        .limit(MAX_DOWNLOAD)
        .read_to_vec()
        .map_err(|e| fail(e.to_string()))
}

/// Access to the weighing-scale APIs: `app.weighing_scale()`.
pub struct WeighingScale<R: Runtime> {
    app: AppHandle<R>,
    transport: Arc<dyn Transport>,
    drivers: RwLock<BTreeMap<String, Arc<Driver>>>,
    readers: Mutex<HashMap<String, Reader>>,
}

struct Reader {
    stop: Arc<AtomicBool>,
    commands: Sender<(String, Sender<Result<()>>)>,
    status: Arc<Mutex<ScaleStatus>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl<R: Runtime> WeighingScale<R> {
    pub(crate) fn new(app: AppHandle<R>, transport: Arc<dyn Transport>) -> Self {
        let mut drivers = BTreeMap::new();
        for json in BUILTIN_DRIVERS {
            match Driver::from_json(json) {
                Ok(d) => {
                    drivers.insert(d.id().to_string(), Arc::new(d));
                }
                Err(e) => log::error!("built-in driver can't load: {e}"),
            }
        }
        let scale = WeighingScale {
            app,
            transport,
            drivers: RwLock::new(drivers),
            readers: Mutex::new(HashMap::new()),
        };
        scale.load_cached_catalog();
        scale
    }

    pub fn list_ports(&self) -> Result<Vec<PortInfo>> {
        self.transport.list_ports()
    }

    pub fn list_drivers(&self) -> Vec<DriverDef> {
        self.drivers
            .read()
            .unwrap()
            .values()
            .map(|d| d.def.clone())
            .collect()
    }

    /// Adds drivers (from a catalog, or written by hand). A driver replaces the one with its id.
    /// Each is checked; the ones that fail are reported and left out.
    pub fn load_drivers(&self, drivers: Vec<serde_json::Value>) -> Vec<DriverLoad> {
        self.add_drivers(drivers, false)
    }

    /// With `only_newer`, a driver doesn't replace one with the same id and a higher version
    /// (a catalog older than the plugin doesn't undo the plugin's fixes).
    fn add_drivers(&self, drivers: Vec<serde_json::Value>, only_newer: bool) -> Vec<DriverLoad> {
        let mut map = self.drivers.write().unwrap();
        drivers
            .into_iter()
            .map(|value| {
                let id = value.get("id").and_then(|v| v.as_str()).map(String::from);
                let version = value
                    .get("version")
                    .and_then(|v| v.as_u64())
                    .map(|v| v as u32);
                let error = match Driver::from_value(value) {
                    Ok(d) => match map.get(d.id()) {
                        Some(have) if only_newer && have.def.version > d.def.version => {
                            Some(format!("version {} is already installed", have.def.version))
                        }
                        _ => {
                            map.insert(d.id().to_string(), Arc::new(d));
                            None
                        }
                    },
                    Err(e) => Some(e.to_string()),
                };
                DriverLoad { id, version, error }
            })
            .collect()
    }

    /// Downloads the driver catalog (default: the latest release of the plugin), checks its
    /// signature against the keys in `catalog-keys.txt`, loads its drivers and keeps it, so the
    /// next start loads it without internet.
    pub fn update_drivers(&self, url: Option<String>) -> Result<CatalogUpdate> {
        let url = url.unwrap_or_else(|| DEFAULT_CATALOG_URL.to_string());
        let catalog = download(&url)?;
        let signature = String::from_utf8_lossy(&download(&format!("{url}.sig"))?).to_string();
        let update = self.apply_catalog(&catalog, &signature)?;
        if let Some(dir) = self.cache_dir() {
            let saved = std::fs::create_dir_all(&dir)
                .and_then(|_| std::fs::write(dir.join("catalog.json.sig"), &signature))
                .and_then(|_| std::fs::write(dir.join("catalog.json"), &catalog));
            if let Err(e) = saved {
                log::warn!("can't keep the driver catalog in {}: {e}", dir.display());
            }
        }
        Ok(update)
    }

    fn apply_catalog(&self, catalog: &[u8], signature: &str) -> Result<CatalogUpdate> {
        let keys = weighing_scale_engine::catalog::parse_keys(TRUSTED_KEYS);
        let parsed = weighing_scale_engine::catalog::verify(catalog, signature, &keys)?;
        Ok(CatalogUpdate {
            version: parsed.version,
            drivers: self.add_drivers(parsed.drivers, true),
        })
    }

    /// The catalog downloaded last time, if it's still there and still verifies.
    fn load_cached_catalog(&self) {
        let Some(dir) = self.cache_dir() else { return };
        let (Ok(catalog), Ok(signature)) = (
            std::fs::read(dir.join("catalog.json")),
            std::fs::read_to_string(dir.join("catalog.json.sig")),
        ) else {
            return;
        };
        match self.apply_catalog(&catalog, &signature) {
            Ok(u) => log::info!("driver catalog {} loaded from {}", u.version, dir.display()),
            Err(e) => log::warn!("the kept driver catalog can't be used: {e}"),
        }
    }

    fn cache_dir(&self) -> Option<std::path::PathBuf> {
        use tauri::Manager;
        self.app
            .path()
            .app_data_dir()
            .ok()
            .map(|d| d.join("weighing-scale"))
    }

    fn driver(&self, id: &str) -> Result<Arc<Driver>> {
        self.drivers
            .read()
            .unwrap()
            .get(id)
            .cloned()
            .ok_or_else(|| Error::UnknownDriver(id.into()))
    }

    /// Recognises the scales on `ports` (default: the USB ports) trying `drivers` (default: all).
    /// Ports already connected are skipped. Ports are tried in parallel; on each, drivers whose USB
    /// hint matches go first, and the first that recognises the scale wins.
    pub fn identify(
        &self,
        ports: Option<Vec<String>>,
        drivers: Option<Vec<String>>,
    ) -> Result<Vec<Found>> {
        let all_ports = self.transport.list_ports()?;
        let busy: Vec<String> = self.readers.lock().unwrap().keys().cloned().collect();
        let candidates: Vec<PortInfo> = match ports {
            Some(names) => names
                .into_iter()
                .map(|n| {
                    all_ports
                        .iter()
                        .find(|p| p.name == n)
                        .cloned()
                        .unwrap_or(PortInfo {
                            name: n,
                            kind: PortKind::Unknown,
                            vid: None,
                            pid: None,
                            serial_number: None,
                            manufacturer: None,
                            product: None,
                        })
                })
                .collect(),
            None => all_ports
                .into_iter()
                .filter(|p| {
                    // On phones and tablets most scales come by Bluetooth.
                    p.kind == PortKind::Usb || (cfg!(mobile) && p.kind == PortKind::Bluetooth)
                })
                .collect(),
        };
        let pool: Vec<Arc<Driver>> = match drivers {
            Some(ids) => ids
                .iter()
                .map(|id| self.driver(id))
                .collect::<Result<_>>()?,
            None => self.drivers.read().unwrap().values().cloned().collect(),
        };

        let threads: Vec<_> = candidates
            .into_iter()
            .filter(|p| !busy.contains(&p.name))
            .map(|port| {
                let transport = self.transport.clone();
                let mut order = pool.clone();
                order.sort_by_key(|d| !usb_hint_matches(d, &port));
                std::thread::spawn(move || identify_port(transport.as_ref(), &port, &order))
            })
            .collect();
        Ok(threads
            .into_iter()
            .filter_map(|t| t.join().ok().flatten())
            .collect())
    }

    /// Starts reading the scale on `port` with `driver_id`. Readings and status changes arrive as
    /// events; a lost port is reopened on its own until `disconnect`.
    pub fn connect(&self, port: String, driver_id: String) -> Result<ScaleStatus> {
        let driver = self.driver(&driver_id)?;
        let mut readers = self.readers.lock().unwrap();
        if readers.contains_key(&port) {
            return Err(Error::AlreadyConnected(port));
        }
        let status = Arc::new(Mutex::new(ScaleStatus {
            port: port.clone(),
            driver_id: driver_id.clone(),
            state: ConnectionState::Connecting,
            error: None,
            last_reading: None,
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let worker = Worker {
            app: self.app.clone(),
            transport: self.transport.clone(),
            port: port.clone(),
            session: Session::new(driver),
            stop: stop.clone(),
            commands: rx,
            status: status.clone(),
        };
        let thread = std::thread::Builder::new()
            .name(format!("weighing-scale {port}"))
            .spawn(move || worker.run())
            .map_err(Error::Io)?;
        let snapshot = status.lock().unwrap().clone();
        readers.insert(
            port,
            Reader {
                stop,
                commands: tx,
                status,
                thread: Some(thread),
            },
        );
        Ok(snapshot)
    }

    pub fn disconnect(&self, port: &str) -> Result<()> {
        let reader = self
            .readers
            .lock()
            .unwrap()
            .remove(port)
            .ok_or_else(|| Error::NotConnected(port.into()))?;
        drop(reader);
        Ok(())
    }

    pub fn status(&self) -> Vec<ScaleStatus> {
        self.readers
            .lock()
            .unwrap()
            .values()
            .map(|r| r.status.lock().unwrap().clone())
            .collect()
    }

    /// Runs the driver's `tare` or `zero` command on a connected scale.
    pub fn command(&self, port: &str, name: &str) -> Result<()> {
        let (tx, rx) = mpsc::channel();
        {
            let readers = self.readers.lock().unwrap();
            let reader = readers
                .get(port)
                .ok_or_else(|| Error::NotConnected(port.into()))?;
            reader
                .commands
                .send((name.to_string(), tx))
                .map_err(|_| Error::NotConnected(port.into()))?;
        }
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| Error::Other(format!("{port} did not run `{name}` in time")))?
    }
}

fn usb_hint_matches(d: &Driver, port: &PortInfo) -> bool {
    let (Some(vid), pid) = (&port.vid, &port.pid) else {
        return false;
    };
    d.def.usb.iter().any(|h| {
        h.vid.eq_ignore_ascii_case(vid)
            && h.pid
                .as_ref()
                .is_none_or(|hp| pid.as_ref().is_some_and(|p| hp.eq_ignore_ascii_case(p)))
    })
}

fn identify_port(
    transport: &dyn Transport,
    port: &PortInfo,
    drivers: &[Arc<Driver>],
) -> Option<Found> {
    for d in drivers {
        let Ok(mut p) = transport.open(&port.name, &d.def.connection) else {
            // The port can't be opened at all: no use trying other drivers.
            return None;
        };
        let mut session = Session::new(d.clone());
        match session.identify(p.as_mut()) {
            Ok(Some(reading)) => {
                return Some(Found {
                    port: port.name.clone(),
                    driver_id: d.id().to_string(),
                    driver_name: d.def.name.clone(),
                    driver_version: d.def.version,
                    reading: (!reading.raw.is_empty()).then_some(reading),
                });
            }
            Ok(None) => {}
            Err(e) => log::debug!("identify {} with {}: {e}", port.name, d.id()),
        }
    }
    None
}

struct Worker<R: Runtime> {
    app: AppHandle<R>,
    transport: Arc<dyn Transport>,
    port: String,
    session: Session,
    stop: Arc<AtomicBool>,
    commands: Receiver<(String, Sender<Result<()>>)>,
    status: Arc<Mutex<ScaleStatus>>,
}

impl<R: Runtime> Worker<R> {
    fn run(mut self) {
        let mut port: Option<BoxPort> = None;
        while !self.stopped() {
            let Some(p) = port.as_mut() else {
                match self
                    .transport
                    .open(&self.port, &self.session.driver().def.connection)
                {
                    Ok(p) => {
                        port = Some(p);
                        self.set_state(ConnectionState::Connecting, None);
                    }
                    Err(e) => {
                        self.set_state(ConnectionState::Disconnected, Some(e.to_string()));
                        self.answer_commands_with(|| Error::NotConnected(self.port.clone()));
                        self.sleep(Duration::from_secs(2));
                    }
                }
                continue;
            };

            while let Ok((name, reply)) = self.commands.try_recv() {
                let r = self.session.command(p.as_mut(), &name).map_err(Error::from);
                let _ = reply.send(r);
            }

            match self.session.read(p.as_mut()) {
                Ok(reading) => {
                    let changed = {
                        let mut s = self.status.lock().unwrap();
                        let changed = s
                            .last_reading
                            .as_ref()
                            .is_none_or(|last| !same(last, &reading));
                        s.last_reading = Some(reading.clone());
                        changed
                    };
                    self.set_state(ConnectionState::Connected, None);
                    if changed {
                        let _ = self.app.emit(
                            EVENT_READING,
                            ReadingEvent {
                                port: self.port.clone(),
                                driver_id: self.session.driver().id().to_string(),
                                reading,
                            },
                        );
                    }
                }
                Err(SessionError::Timeout { last_error }) => {
                    self.set_state(ConnectionState::Silent, last_error.map(|e| e.to_string()));
                }
                Err(SessionError::Io(e)) => {
                    port = None;
                    self.set_state(ConnectionState::Disconnected, Some(e.to_string()));
                    continue;
                }
                Err(e) => log::debug!("{}: {e}", self.port),
            }

            if let ReadingMode::Poll { interval_ms, .. } = self.session.driver().def.reading {
                self.sleep(Duration::from_millis(interval_ms));
            }
        }
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    /// Sleeps in short steps, so `disconnect` doesn't wait.
    fn sleep(&self, d: Duration) {
        let step = Duration::from_millis(50);
        let mut left = d;
        while !left.is_zero() && !self.stopped() {
            let s = left.min(step);
            std::thread::sleep(s);
            left -= s;
        }
    }

    fn answer_commands_with(&self, err: impl Fn() -> Error) {
        while let Ok((_, reply)) = self.commands.try_recv() {
            let _ = reply.send(Err(err()));
        }
    }

    fn set_state(&self, state: ConnectionState, error: Option<String>) {
        let snapshot = {
            let mut s = self.status.lock().unwrap();
            if s.state == state && s.error == error {
                return;
            }
            s.state = state;
            s.error = error;
            s.clone()
        };
        let _ = self.app.emit(EVENT_STATUS, snapshot);
    }
}

/// Two readings say the same (the raw frame may differ in noise the driver ignores).
fn same(a: &weighing_scale_engine::Reading, b: &weighing_scale_engine::Reading) -> bool {
    a.weight.as_ref().map(|w| w.kg) == b.weight.as_ref().map(|w| w.kg)
        && a.stable == b.stable
        && a.overload == b.overload
        && a.negative == b.negative
        && a.zero == b.zero
        && a.net == b.net
}
