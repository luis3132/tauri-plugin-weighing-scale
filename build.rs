use std::fmt::Write as _;
use std::path::PathBuf;

const COMMANDS: &[&str] = &[
    "list_ports",
    "list_drivers",
    "load_drivers",
    "update_drivers",
    "identify",
    "connect",
    "disconnect",
    "status",
    "tare",
    "zero",
];

fn main() {
    embed_drivers();
    tauri_plugin::Builder::new(COMMANDS)
        .android_path("android")
        .ios_path("ios")
        .build();
}

/// The drivers in `drivers/` ship inside the plugin, so it works without internet.
fn embed_drivers() {
    let dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("drivers");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("drivers/")
        .map(|e| e.unwrap().path())
        .filter(|p| {
            let name = p.file_name().unwrap().to_string_lossy();
            name.ends_with(".json") && !name.ends_with(".schema.json")
        })
        .collect();
    files.sort();
    let mut code = String::from("pub(crate) const BUILTIN_DRIVERS: &[&str] = &[\n");
    for f in files {
        println!("cargo:rerun-if-changed={}", f.display());
        writeln!(code, "    include_str!({:?}),", f.display().to_string()).unwrap();
    }
    code.push_str("];\n");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("builtin_drivers.rs");
    std::fs::write(out, code).unwrap();
}
