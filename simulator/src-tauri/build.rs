use std::fmt::Write as _;
use std::path::PathBuf;

fn main() {
    // The simulator ships every driver of the repository.
    let dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../drivers");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("drivers/")
        .map(|e| e.unwrap().path())
        .filter(|p| {
            let n = p.file_name().unwrap().to_string_lossy();
            n.ends_with(".json") && !n.ends_with(".schema.json")
        })
        .collect();
    files.sort();
    let mut code = String::from("pub(crate) const DRIVERS: &[&str] = &[\n");
    for f in files {
        println!("cargo:rerun-if-changed={}", f.display());
        let path = f.canonicalize().unwrap();
        writeln!(code, "    include_str!({:?}),", path.display().to_string()).unwrap();
    }
    code.push_str("];\n");
    std::fs::write(
        PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("drivers.rs"),
        code,
    )
    .unwrap();
    tauri_build::build()
}
