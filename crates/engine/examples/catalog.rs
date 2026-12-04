//! Builds and signs the driver catalog. Used by the release workflow.
//!
//! ```text
//! cargo run -p weighing-scale-engine --features catalog --example catalog -- keygen <private-key-file>
//! cargo run -p weighing-scale-engine --features catalog --example catalog -- build <drivers-dir> <version> <out-dir> [keys-file]
//! ```
//!
//! `build` writes `catalog.json`; with the private key in `CATALOG_SIGNING_KEY` it also writes
//! `catalog.json.sig`, and with a keys file it checks the signature against it (so a wrong
//! secret fails the release instead of publishing a catalog no app accepts).

use std::path::PathBuf;
use std::process::exit;

use weighing_scale_engine::catalog;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("keygen") if args.len() == 2 => keygen(&PathBuf::from(&args[1])),
        Some("build") if (4..=5).contains(&args.len()) => build(&args[1], &args[2], &args[3], args.get(4)),
        _ => Err("usage: catalog keygen <private-key-file> | catalog build <drivers-dir> <version> <out-dir> [keys-file]".into()),
    };
    if let Err(e) = result {
        eprintln!("error: {e}");
        exit(1);
    }
}

fn keygen(path: &PathBuf) -> Result<(), String> {
    if path.exists() {
        return Err(format!(
            "{} already exists; not overwriting a key",
            path.display()
        ));
    }
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).map_err(|e| e.to_string())?;
    let private = catalog::private_key_from_seed(seed);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, format!("{private}\n")).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| e.to_string())?;
    }
    println!(
        "Private key written to {} (keep it secret).",
        path.display()
    );
    println!("Public key (add it to catalog-keys.txt):");
    println!(
        "{}",
        catalog::public_key_of(&private).map_err(|e| e.to_string())?
    );
    Ok(())
}

fn build(drivers: &str, version: &str, out: &str, keys: Option<&String>) -> Result<(), String> {
    let bytes = catalog::build(&PathBuf::from(drivers), version).map_err(|e| e.to_string())?;
    let out = PathBuf::from(out);
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    std::fs::write(out.join("catalog.json"), &bytes).map_err(|e| e.to_string())?;
    println!("catalog.json: {} bytes", bytes.len());

    let Ok(private) = std::env::var("CATALOG_SIGNING_KEY") else {
        if keys.is_some() {
            return Err("CATALOG_SIGNING_KEY is not set: can't sign the catalog".into());
        }
        println!("CATALOG_SIGNING_KEY not set: catalog left unsigned");
        return Ok(());
    };
    let signature = catalog::sign(&bytes, &private).map_err(|e| e.to_string())?;
    std::fs::write(out.join("catalog.json.sig"), format!("{signature}\n"))
        .map_err(|e| e.to_string())?;
    if let Some(keys) = keys {
        let text = std::fs::read_to_string(keys).map_err(|e| format!("{keys}: {e}"))?;
        catalog::verify(&bytes, &signature, &catalog::parse_keys(&text))
            .map_err(|e| format!("the signature doesn't verify with {keys}: {e}. Is CATALOG_SIGNING_KEY the right key?"))?;
        println!("catalog.json.sig: verified with {keys}");
    }
    Ok(())
}
