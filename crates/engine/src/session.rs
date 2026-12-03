//! Talking to a scale through any port: serial, USB, Bluetooth or a simulated one.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::bytes;
use crate::driver::{CompiledStep, Driver, ReadingMode};
use crate::error::{ParseError, SessionError};
use crate::parse::{Parser, Reading};

/// A connection to a scale. The engine doesn't open it; whoever owns the port (the plugin, a
/// test, the simulator) implements this.
pub trait Port {
    fn write_all(&mut self, data: &[u8]) -> std::io::Result<()>;
    /// Waits up to `timeout` for bytes and returns how many came. `Ok(0)` means nothing came in time.
    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> std::io::Result<usize>;
}

impl<P: Port + ?Sized> Port for &mut P {
    fn write_all(&mut self, data: &[u8]) -> std::io::Result<()> {
        (**self).write_all(data)
    }
    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> std::io::Result<usize> {
        (**self).read(buf, timeout)
    }
}

/// A conversation with one scale using one driver.
#[derive(Debug, Clone)]
pub struct Session {
    driver: Arc<Driver>,
    parser: Parser,
    queued: VecDeque<Result<Reading, ParseError>>,
}

impl Session {
    pub fn new(driver: Arc<Driver>) -> Self {
        Session {
            driver,
            parser: Parser::new(),
            queued: VecDeque::new(),
        }
    }

    pub fn driver(&self) -> &Arc<Driver> {
        &self.driver
    }

    /// Gets one reading: asks for it (poll) or waits for the next one (continuous).
    pub fn read(&mut self, port: &mut dyn Port) -> Result<Reading, SessionError> {
        let driver = self.driver.clone();
        let timeout = match &driver.def.reading {
            ReadingMode::Poll {
                steps, timeout_ms, ..
            } => {
                self.parser.clear();
                self.queued.clear();
                let steps = driver.steps(steps);
                self.run(port, &steps)?;
                *timeout_ms
            }
            ReadingMode::Continuous { timeout_ms } => *timeout_ms,
        };
        let mut last_error = None;
        while let Some(r) = self.queued.pop_front() {
            match r {
                Ok(reading) if self.queued.is_empty() => return Ok(reading),
                Ok(_) => {}
                Err(e) => last_error = Some(e),
            }
        }
        let deadline = Instant::now() + Duration::from_millis(timeout);
        let mut buf = [0u8; 256];
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(SessionError::Timeout { last_error });
            }
            let n = port.read(&mut buf, remaining)?;
            if n == 0 {
                return Err(SessionError::Timeout { last_error });
            }
            let mut latest = None;
            for r in self.parser.push(&self.driver, &buf[..n]) {
                match r {
                    Ok(reading) => latest = Some(reading),
                    Err(e) => last_error = Some(e),
                }
            }
            if let Some(reading) = latest {
                return Ok(reading);
            }
        }
    }

    /// Runs the driver's `tare` or `zero` command.
    pub fn command(&mut self, port: &mut dyn Port, name: &str) -> Result<(), SessionError> {
        let driver = self.driver.clone();
        let steps = match name {
            "tare" => &driver.def.commands.tare,
            "zero" => &driver.def.commands.zero,
            _ => return Err(SessionError::NoCommand(name.into())),
        };
        if steps.is_empty() {
            return Err(SessionError::NoCommand(name.into()));
        }
        let steps = driver.steps(steps);
        self.run(port, &steps)
    }

    /// Checks whether the scale on this port speaks this driver. `Ok(Some)` with the reading
    /// that proved it (or a placeholder if the driver doesn't need one), `Ok(None)` if it doesn't.
    pub fn identify(&mut self, port: &mut dyn Port) -> Result<Option<Reading>, SessionError> {
        self.parser.clear();
        self.queued.clear();
        let (steps, reading) = match &self.driver.def.identify {
            Some(i) => (self.driver.steps(&i.steps), i.reading),
            None => (Vec::new(), true),
        };
        match self.run(port, &steps) {
            Ok(()) => {}
            Err(SessionError::Timeout { .. } | SessionError::Unexpected(_)) => return Ok(None),
            Err(e) => return Err(e),
        }
        if !reading {
            return Ok(Some(Reading {
                weight: None,
                stable: false,
                overload: false,
                negative: false,
                zero: false,
                net: false,
                response: "identify".into(),
                raw: String::new(),
            }));
        }
        match self.read(port) {
            Ok(r) => Ok(Some(r)),
            Err(
                SessionError::Timeout { .. } | SessionError::Parse(_) | SessionError::Unexpected(_),
            ) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Runs conversation steps. Bytes left over after an `expect` go to the parser.
    pub fn run(&mut self, port: &mut dyn Port, steps: &[CompiledStep]) -> Result<(), SessionError> {
        for step in steps {
            match step {
                CompiledStep::Send(data) => port.write_all(data)?,
                CompiledStep::Wait(ms) => std::thread::sleep(Duration::from_millis(*ms)),
                CompiledStep::Expect { regex, timeout_ms } => {
                    let deadline = Instant::now() + Duration::from_millis(*timeout_ms);
                    let mut got = Vec::new();
                    let mut buf = [0u8; 256];
                    loop {
                        if let Some(m) = regex.find(&got) {
                            let rest = got[m.end()..].to_vec();
                            let results = self.parser.push(&self.driver, &rest);
                            self.queued.extend(results);
                            break;
                        }
                        let remaining = deadline.saturating_duration_since(Instant::now());
                        let n = if remaining.is_zero() {
                            0
                        } else {
                            port.read(&mut buf, remaining)?
                        };
                        if n == 0 {
                            return Err(if got.is_empty() {
                                SessionError::Timeout { last_error: None }
                            } else {
                                SessionError::Unexpected(bytes::show(&got))
                            });
                        }
                        got.extend_from_slice(&buf[..n]);
                    }
                }
            }
        }
        Ok(())
    }
}
