use tauri::{AppHandle, Runtime, command};
use weighing_scale_engine::DriverDef;

use crate::models::*;
use crate::{Result, WeighingScaleExt};

// The commands that wait on a scale run on a blocking thread, so the app never freezes.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| crate::Error::Other(e.to_string()))?
}

#[command]
pub(crate) async fn list_ports<R: Runtime>(app: AppHandle<R>) -> Result<Vec<PortInfo>> {
    blocking(move || app.weighing_scale().list_ports()).await
}

#[command]
pub(crate) fn list_drivers<R: Runtime>(app: AppHandle<R>) -> Vec<DriverDef> {
    app.weighing_scale().list_drivers()
}

#[command]
pub(crate) fn load_drivers<R: Runtime>(
    app: AppHandle<R>,
    drivers: Vec<serde_json::Value>,
) -> Vec<DriverLoad> {
    app.weighing_scale().load_drivers(drivers)
}

#[command]
pub(crate) async fn update_drivers<R: Runtime>(
    app: AppHandle<R>,
    url: Option<String>,
) -> Result<CatalogUpdate> {
    blocking(move || app.weighing_scale().update_drivers(url)).await
}

#[command]
pub(crate) async fn identify<R: Runtime>(
    app: AppHandle<R>,
    ports: Option<Vec<String>>,
    drivers: Option<Vec<String>>,
) -> Result<Vec<Found>> {
    blocking(move || app.weighing_scale().identify(ports, drivers)).await
}

#[command]
pub(crate) fn connect<R: Runtime>(
    app: AppHandle<R>,
    port: String,
    driver_id: String,
) -> Result<ScaleStatus> {
    app.weighing_scale().connect(port, driver_id)
}

#[command]
pub(crate) async fn disconnect<R: Runtime>(app: AppHandle<R>, port: String) -> Result<()> {
    blocking(move || app.weighing_scale().disconnect(&port)).await
}

#[command]
pub(crate) fn status<R: Runtime>(app: AppHandle<R>) -> Vec<ScaleStatus> {
    app.weighing_scale().status()
}

#[command]
pub(crate) async fn tare<R: Runtime>(app: AppHandle<R>, port: String) -> Result<()> {
    blocking(move || app.weighing_scale().command(&port, "tare")).await
}

#[command]
pub(crate) async fn zero<R: Runtime>(app: AppHandle<R>, port: String) -> Result<()> {
    blocking(move || app.weighing_scale().command(&port, "zero")).await
}
