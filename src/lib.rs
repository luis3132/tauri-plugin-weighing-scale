//! Read weighing scales from a Tauri app. See the README.

use std::sync::Arc;

use tauri::{
    Manager, Runtime,
    plugin::{Builder, TauriPlugin},
};

#[cfg(desktop)]
mod desktop;
#[cfg(mobile)]
mod mobile;

mod commands;
mod error;
mod models;
mod scale;
mod transport;

pub use error::{Error, Result};
pub use models::*;
pub use scale::WeighingScale;
pub use transport::{BoxPort, Transport};
/// The engine: drivers, readings, sessions and the simulated scale.
pub use weighing_scale_engine as engine;

/// Extensions to [`tauri::App`], [`tauri::AppHandle`] and [`tauri::Window`] to access the weighing-scale APIs.
pub trait WeighingScaleExt<R: Runtime> {
    fn weighing_scale(&self) -> &WeighingScale<R>;
}

impl<R: Runtime, T: Manager<R>> crate::WeighingScaleExt<R> for T {
    fn weighing_scale(&self) -> &WeighingScale<R> {
        self.state::<WeighingScale<R>>().inner()
    }
}

/// Initializes the plugin.
pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("weighing-scale")
        .invoke_handler(tauri::generate_handler![
            commands::list_ports,
            commands::list_drivers,
            commands::load_drivers,
            commands::update_drivers,
            commands::identify,
            commands::connect,
            commands::disconnect,
            commands::status,
            commands::tare,
            commands::zero,
        ])
        .setup(|app, api| {
            #[cfg(mobile)]
            let transport = mobile::init(app, api)?;
            #[cfg(desktop)]
            let transport = desktop::init(app, api)?;
            app.manage(WeighingScale::new(app.clone(), Arc::new(transport)));
            Ok(())
        })
        .build()
}
