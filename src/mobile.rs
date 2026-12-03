//! Android and iOS: the native side (Kotlin, Swift) owns the connection and passes bytes.
//! The engine, the drivers and the reader are the same as on desktop.

use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tauri::{
    AppHandle, Runtime,
    plugin::{PluginApi, PluginHandle},
};
use weighing_scale_engine::{Connection, Port};

use crate::Result;
use crate::models::PortInfo;
use crate::transport::{BoxPort, Transport};

#[cfg(target_os = "ios")]
tauri::ios_plugin_binding!(init_plugin_weighing_scale);

pub fn init<R: Runtime, C: DeserializeOwned>(
    _app: &AppHandle<R>,
    api: PluginApi<R, C>,
) -> Result<NativeTransport<R>> {
    #[cfg(target_os = "android")]
    let handle =
        api.register_android_plugin("com.luis3132.weighing_scale", "WeighingScalePlugin")?;
    #[cfg(target_os = "ios")]
    let handle = api.register_ios_plugin(init_plugin_weighing_scale)?;
    Ok(NativeTransport(handle))
}

pub struct NativeTransport<R: Runtime>(PluginHandle<R>);

#[derive(Deserialize)]
struct PortsResponse {
    ports: Vec<PortInfo>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OpenRequest<'a> {
    port: &'a str,
    connection: &'a Connection,
}

#[derive(Deserialize)]
struct OpenResponse {
    handle: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WriteRequest<'a> {
    handle: &'a str,
    data: &'a [u8],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReadRequest<'a> {
    handle: &'a str,
    max: usize,
    timeout_ms: u64,
}

#[derive(Deserialize)]
struct ReadResponse {
    data: Vec<u8>,
}

#[derive(Serialize)]
struct CloseRequest<'a> {
    handle: &'a str,
}

impl<R: Runtime> Transport for NativeTransport<R> {
    fn list_ports(&self) -> Result<Vec<PortInfo>> {
        let r: PortsResponse = self.0.run_mobile_plugin("listPorts", ())?;
        Ok(r.ports)
    }

    fn open(&self, port: &str, connection: &Connection) -> Result<BoxPort> {
        let r: OpenResponse = self
            .0
            .run_mobile_plugin("open", OpenRequest { port, connection })?;
        Ok(Box::new(NativePort {
            plugin: self.0.clone(),
            handle: r.handle,
        }))
    }
}

struct NativePort<R: Runtime> {
    plugin: PluginHandle<R>,
    handle: String,
}

impl<R: Runtime> Port for NativePort<R> {
    fn write_all(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.plugin
            .run_mobile_plugin::<serde_json::Value>(
                "write",
                WriteRequest {
                    handle: &self.handle,
                    data,
                },
            )
            .map(|_| ())
            .map_err(std::io::Error::other)
    }

    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> std::io::Result<usize> {
        let r: ReadResponse = self
            .plugin
            .run_mobile_plugin(
                "read",
                ReadRequest {
                    handle: &self.handle,
                    max: buf.len(),
                    timeout_ms: timeout.as_millis() as u64,
                },
            )
            .map_err(std::io::Error::other)?;
        let n = r.data.len().min(buf.len());
        buf[..n].copy_from_slice(&r.data[..n]);
        Ok(n)
    }
}

impl<R: Runtime> Drop for NativePort<R> {
    fn drop(&mut self) {
        let _ = self.plugin.run_mobile_plugin::<serde_json::Value>(
            "close",
            CloseRequest {
                handle: &self.handle,
            },
        );
    }
}
