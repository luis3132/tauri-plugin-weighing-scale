//! The whole plugin against real (pseudo) serial ports: a simulated scale answers on the other
//! side of a pty with each driver; the plugin must recognise it, read it and tare it.
#![cfg(any(target_os = "linux", target_os = "macos"))]

use std::ffi::CStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use tauri_plugin_weighing_scale::engine::{Driver, ReadingMode, ScaleState, Simulator};
use tauri_plugin_weighing_scale::{ConnectionState, WeighingScaleExt};

struct FakeScale {
    path: String,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    _slave: libc::c_int,
}

impl Drop for FakeScale {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Opens a pty and answers on its master side like `driver` would.
fn fake_scale(driver: Arc<Driver>, state: ScaleState) -> FakeScale {
    let (mut master, mut slave) = (0, 0);
    let ok = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    assert_eq!(ok, 0, "openpty");
    let path = unsafe { CStr::from_ptr(libc::ttyname(slave)) }
        .to_string_lossy()
        .to_string();
    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = stop.clone();
    let thread = std::thread::spawn(move || {
        let mut sim = Simulator::new();
        let interval = driver
            .def
            .simulation
            .as_ref()
            .and_then(|s| s.interval_ms)
            .unwrap_or(100);
        let continuous = matches!(driver.def.reading, ReadingMode::Continuous { .. });
        let mut next = Instant::now();
        let mut buf = [0u8; 256];
        while !stop2.load(Ordering::SeqCst) {
            let mut fds = libc::pollfd {
                fd: master,
                events: libc::POLLIN,
                revents: 0,
            };
            let ready = unsafe { libc::poll(&mut fds, 1, 10) };
            if ready > 0 && fds.revents & libc::POLLIN != 0 {
                let n = unsafe { libc::read(master, buf.as_mut_ptr().cast(), buf.len()) };
                if n > 0 {
                    let answer = sim.receive(&driver, &buf[..n as usize], &state);
                    write_all(master, &answer);
                }
            }
            if continuous && Instant::now() >= next {
                next = Instant::now() + Duration::from_millis(interval);
                if let Some(frame) = driver.simulate(&state) {
                    write_all(master, &frame);
                }
            }
        }
        unsafe { libc::close(master) };
    });
    FakeScale {
        path,
        stop,
        thread: Some(thread),
        _slave: slave,
    }
}

fn write_all(fd: libc::c_int, mut data: &[u8]) {
    while !data.is_empty() {
        let n = unsafe { libc::write(fd, data.as_ptr().cast(), data.len()) };
        if n <= 0 {
            return;
        }
        data = &data[n as usize..];
    }
}

fn app() -> tauri::App<tauri::test::MockRuntime> {
    tauri::test::mock_builder()
        .plugin(tauri_plugin_weighing_scale::init())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("app")
}

#[test]
fn recognises_reads_and_tares_every_driver_over_a_pty() {
    let app = app();
    let scale = app.weighing_scale();
    for def in scale.list_drivers() {
        let driver = Arc::new(Driver::compile(def).unwrap());
        let id = driver.id().to_string();
        let sim = driver.def.simulation.clone().unwrap();
        let state = ScaleState::measure(&sim, 1.5, 0.0, true);
        let fake = fake_scale(driver.clone(), state);

        let found = scale.identify(Some(vec![fake.path.clone()]), None).unwrap();
        assert_eq!(found.len(), 1, "{id}: {found:?}");
        assert_eq!(
            found[0].driver_id, id,
            "{id} was recognised as {}",
            found[0].driver_id
        );

        scale.connect(fake.path.clone(), id.clone()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let reading = loop {
            let st = scale
                .status()
                .into_iter()
                .find(|s| s.port == fake.path)
                .unwrap();
            if st.state == ConnectionState::Connected
                && let Some(r) = st.last_reading
            {
                break r;
            }
            assert!(Instant::now() < deadline, "{id}: no reading; status {st:?}");
            std::thread::sleep(Duration::from_millis(20));
        };
        let kg = reading
            .weight
            .as_ref()
            .unwrap_or_else(|| panic!("{id}: {reading:?}"))
            .kg;
        assert!(
            (kg - state.weight_kg).abs() < 1e-9,
            "{id}: read {kg}, shown {}",
            state.weight_kg
        );

        if !driver.def.commands.tare.is_empty() {
            scale
                .command(&fake.path, "tare")
                .unwrap_or_else(|e| panic!("{id}: tare: {e}"));
        } else {
            assert!(
                scale.command(&fake.path, "tare").is_err(),
                "{id}: no tare command"
            );
        }
        scale.disconnect(&fake.path).unwrap();
        assert!(scale.status().is_empty());
    }
}
