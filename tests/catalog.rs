//! `update_drivers` against a local HTTP server: a catalog signed with an unknown key is refused;
//! one signed with the real key (only when `CATALOG_SIGNING_KEY` is set) loads and is kept.
#![cfg(target_os = "linux")]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;

use tauri_plugin_weighing_scale::engine::catalog;
use tauri_plugin_weighing_scale::{Error, WeighingScaleExt};

/// Serves `catalog.json` and `catalog.json.sig` until the test ends. Returns the catalog's URL.
fn serve(catalog: Vec<u8>, signature: String) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/catalog.json", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { continue };
            let mut req = [0u8; 2048];
            let n = s.read(&mut req).unwrap_or(0);
            let line = String::from_utf8_lossy(&req[..n]);
            let body: &[u8] = if line.starts_with("GET /catalog.json.sig ") {
                signature.as_bytes()
            } else if line.starts_with("GET /catalog.json ") {
                &catalog
            } else {
                let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\n\r\n");
                continue;
            };
            let _ = write!(
                s,
                "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            let _ = s.write_all(body);
        }
    });
    url
}

fn app() -> tauri::App<tauri::test::MockRuntime> {
    tauri::test::mock_builder()
        .plugin(tauri_plugin_weighing_scale::init())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("app")
}

fn catalog_with_new_driver() -> Vec<u8> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("drivers");
    let built = catalog::build(&dir, "0.0.0-test").unwrap();
    let mut c: catalog::Catalog = serde_json::from_slice(&built).unwrap();
    let mut extra = c.drivers[0].clone();
    extra["id"] = "test-catalog-driver".into();
    c.drivers.push(extra);
    serde_json::to_vec_pretty(&c).unwrap()
}

#[test]
fn update_drivers_checks_the_signature_and_keeps_the_catalog() {
    let data = std::env::temp_dir().join(format!("ws-catalog-test-{}", std::process::id()));
    // The app keeps the catalog in its data folder: point it at a temporary one.
    unsafe { std::env::set_var("XDG_DATA_HOME", &data) };

    let catalog = catalog_with_new_driver();

    // Signed by a key the plugin doesn't trust.
    let stranger = catalog::private_key_from_seed([42u8; 32]);
    let url = serve(catalog.clone(), catalog::sign(&catalog, &stranger).unwrap());
    let app = app();
    match app.weighing_scale().update_drivers(Some(url)) {
        Err(Error::Catalog(catalog::CatalogError::Untrusted)) => {}
        other => panic!("expected Untrusted, got {other:?}"),
    }
    assert!(
        !app.weighing_scale()
            .list_drivers()
            .iter()
            .any(|d| d.id == "test-catalog-driver")
    );

    // Signed by the real key: only where it is available.
    let Ok(key) = std::env::var("CATALOG_SIGNING_KEY") else {
        eprintln!("CATALOG_SIGNING_KEY not set: the trusted-key half is skipped");
        let _ = std::fs::remove_dir_all(&data);
        return;
    };
    let url = serve(catalog.clone(), catalog::sign(&catalog, &key).unwrap());
    let update = app.weighing_scale().update_drivers(Some(url)).unwrap();
    assert_eq!(update.version, "0.0.0-test");
    assert!(update.drivers.iter().all(|d| d.error.is_none()));
    drop(app);

    // A new start loads the kept catalog without downloading anything.
    let app = self::app();
    assert!(
        app.weighing_scale()
            .list_drivers()
            .iter()
            .any(|d| d.id == "test-catalog-driver")
    );
    let _ = std::fs::remove_dir_all(&data);
}
