//! The scale's side of the cable. Test tool, not production code.
//!
//! - Linux and macOS: a pseudo-terminal. The host opens its path like any serial port
//!   (baud rate and parity are accepted and ignored).
//! - Windows: one end of a virtual null-modem pair (com0com); the host opens the other end.

use std::io;

pub trait Link: Send {
    /// Waits up to `timeout_ms` for bytes. `Ok(0)`: nothing came.
    fn read(&mut self, buf: &mut [u8], timeout_ms: i32) -> io::Result<usize>;
    fn write_all(&mut self, data: &[u8]) -> io::Result<()>;
    /// The path the host opens.
    fn host_path(&self) -> String;
}

#[cfg(unix)]
pub use pty::Pty;

#[cfg(unix)]
mod pty {
    use std::ffi::CStr;
    use std::io;
    use std::path::PathBuf;

    use super::Link;

    pub struct Pty {
        master: libc::c_int,
        slave: libc::c_int,
        path: String,
        alias: Option<PathBuf>,
    }

    impl Pty {
        /// Opens a pseudo-terminal in raw mode, and links `<temp>/weighing-scale-simulator` to it
        /// so the path stays the same between runs.
        pub fn open() -> io::Result<Pty> {
            let (mut master, mut slave) = (0, 0);
            let r = unsafe {
                libc::openpty(
                    &mut master,
                    &mut slave,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            if r != 0 {
                return Err(io::Error::last_os_error());
            }
            unsafe {
                let mut t: libc::termios = std::mem::zeroed();
                if libc::tcgetattr(slave, &mut t) == 0 {
                    libc::cfmakeraw(&mut t);
                    libc::tcsetattr(slave, libc::TCSANOW, &t);
                }
            }
            let name = unsafe { libc::ttyname(slave) };
            if name.is_null() {
                return Err(io::Error::last_os_error());
            }
            let path = unsafe { CStr::from_ptr(name) }
                .to_string_lossy()
                .to_string();
            let alias = std::env::temp_dir().join("weighing-scale-simulator");
            let _ = std::fs::remove_file(&alias);
            let alias = std::os::unix::fs::symlink(&path, &alias)
                .ok()
                .map(|_| alias);
            Ok(Pty {
                master,
                slave,
                path,
                alias,
            })
        }

        pub fn alias(&self) -> Option<String> {
            self.alias.as_ref().map(|a| a.display().to_string())
        }
    }

    impl Link for Pty {
        fn read(&mut self, buf: &mut [u8], timeout_ms: i32) -> io::Result<usize> {
            let mut fds = libc::pollfd {
                fd: self.master,
                events: libc::POLLIN,
                revents: 0,
            };
            let ready = unsafe { libc::poll(&mut fds, 1, timeout_ms) };
            if ready < 0 {
                return Err(io::Error::last_os_error());
            }
            if ready == 0 || fds.revents & libc::POLLIN == 0 {
                return Ok(0);
            }
            let n = unsafe { libc::read(self.master, buf.as_mut_ptr().cast(), buf.len()) };
            if n < 0 {
                let e = io::Error::last_os_error();
                // EIO when no one has the other side open: not an error for a scale.
                return if e.raw_os_error() == Some(libc::EIO) {
                    Ok(0)
                } else {
                    Err(e)
                };
            }
            Ok(n as usize)
        }

        fn write_all(&mut self, mut data: &[u8]) -> io::Result<()> {
            while !data.is_empty() {
                let n = unsafe { libc::write(self.master, data.as_ptr().cast(), data.len()) };
                if n < 0 {
                    return Err(io::Error::last_os_error());
                }
                data = &data[n as usize..];
            }
            Ok(())
        }

        fn host_path(&self) -> String {
            self.path.clone()
        }
    }

    impl Drop for Pty {
        fn drop(&mut self) {
            if let Some(a) = &self.alias {
                let _ = std::fs::remove_file(a);
            }
            unsafe {
                libc::close(self.master);
                libc::close(self.slave);
            }
        }
    }
}

#[cfg(windows)]
pub use com::ComPort;

#[cfg(windows)]
mod com {
    use std::io::{self, ErrorKind, Read, Write};
    use std::time::Duration;

    use super::Link;

    pub struct ComPort {
        port: Box<dyn serialport::SerialPort>,
        name: String,
    }

    impl ComPort {
        pub fn open(name: &str) -> io::Result<ComPort> {
            let port = serialport::new(name, 9600)
                .timeout(Duration::from_millis(10))
                .open()
                .map_err(io::Error::other)?;
            Ok(ComPort {
                port,
                name: name.to_string(),
            })
        }

        pub fn list() -> Vec<String> {
            serialport::available_ports()
                .map(|v| v.into_iter().map(|p| p.port_name).collect())
                .unwrap_or_default()
        }
    }

    impl Link for ComPort {
        fn read(&mut self, buf: &mut [u8], timeout_ms: i32) -> io::Result<usize> {
            self.port
                .set_timeout(Duration::from_millis(timeout_ms.max(1) as u64))
                .map_err(io::Error::other)?;
            match self.port.read(buf) {
                Ok(n) => Ok(n),
                Err(e) if e.kind() == ErrorKind::TimedOut => Ok(0),
                Err(e) => Err(e),
            }
        }

        fn write_all(&mut self, data: &[u8]) -> io::Result<()> {
            Write::write_all(&mut self.port, data)?;
            self.port.flush()
        }

        fn host_path(&self) -> String {
            format!("the other end of {}", self.name)
        }
    }
}
