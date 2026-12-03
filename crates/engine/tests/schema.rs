//! `drivers/driver.schema.json` is generated from the Rust types. Regenerate it with
//! `UPDATE_SCHEMA=1 cargo test -p weighing-scale-engine --features schema --test schema`.
#![cfg(feature = "schema")]

use std::path::PathBuf;

#[test]
fn driver_schema_is_up_to_date() {
    let mut schema =
        serde_json::to_value(schemars::schema_for!(weighing_scale_engine::DriverDef)).unwrap();
    schema["title"] = "Weighing scale driver".into();
    let text = serde_json::to_string_pretty(&schema).unwrap() + "\n";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../drivers/driver.schema.json");
    if std::env::var_os("UPDATE_SCHEMA").is_some() {
        std::fs::write(&path, &text).unwrap();
        return;
    }
    let current = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        current == text,
        "drivers/driver.schema.json is out of date; regenerate it (see this file's header)"
    );
}
