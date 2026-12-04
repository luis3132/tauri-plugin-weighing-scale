//! The driver catalog: every driver of a release in one signed file.
//!
//! The release workflow builds `catalog.json` from `drivers/`, signs its exact bytes with
//! Ed25519 and publishes both files (`catalog.json`, `catalog.json.sig`) with the release.
//! An app downloads them, checks the signature against the public keys it trusts, and only
//! then loads the drivers. The signature is over the file's bytes, not over parsed JSON:
//! what is checked is exactly what was signed.
//!
//! Keys and signatures are base64: the public key is 32 bytes, the private key is the 32-byte
//! seed, the signature 64 bytes.

use std::path::Path;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};

use crate::driver::{Driver, ENGINE_VERSION};

/// Version of the catalog file layout.
pub const CATALOG_FORMAT: u32 = 1;

/// The catalog file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Catalog {
    pub format: u32,
    /// Release the catalog comes from (`0.2.0`).
    pub version: String,
    /// Engine version of that release. Each driver still says the engine it needs.
    pub engine: u32,
    /// The drivers, as written in their files.
    pub drivers: Vec<serde_json::Value>,
}

#[derive(Debug, thiserror::Error)]
pub enum CatalogError {
    #[error("bad key: {0}")]
    BadKey(String),
    #[error("the signature is not valid base64 Ed25519")]
    BadSignature,
    #[error("the catalog is not signed by any of the trusted keys")]
    Untrusted,
    #[error("no trusted key given")]
    NoKeys,
    #[error("invalid catalog: {0}")]
    Json(#[from] serde_json::Error),
    #[error("catalog format {0} is newer than this engine understands; update the plugin")]
    Format(u32),
    #[error("{0}")]
    Build(String),
}

/// Checks `catalog` (its exact bytes) against `signature` with any of `public_keys`, then reads it.
pub fn verify(
    catalog: &[u8],
    signature: &str,
    public_keys: &[String],
) -> Result<Catalog, CatalogError> {
    let keys: Vec<VerifyingKey> = public_keys
        .iter()
        .map(|k| k.trim())
        .filter(|k| !k.is_empty())
        .map(public_key)
        .collect::<Result<_, _>>()?;
    if keys.is_empty() {
        return Err(CatalogError::NoKeys);
    }
    let sig = STANDARD
        .decode(signature.trim())
        .map_err(|_| CatalogError::BadSignature)?;
    let sig = Signature::from_slice(&sig).map_err(|_| CatalogError::BadSignature)?;
    if !keys.iter().any(|k| k.verify(catalog, &sig).is_ok()) {
        return Err(CatalogError::Untrusted);
    }
    let parsed: Catalog = serde_json::from_slice(catalog)?;
    if parsed.format > CATALOG_FORMAT {
        return Err(CatalogError::Format(parsed.format));
    }
    Ok(parsed)
}

/// Reads a list of public keys: one base64 key per line; blank lines and `#` comments ignored.
pub fn parse_keys(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| l.split('#').next().unwrap_or("").trim())
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect()
}

fn public_key(b64: &str) -> Result<VerifyingKey, CatalogError> {
    let bytes = STANDARD
        .decode(b64)
        .map_err(|e| CatalogError::BadKey(e.to_string()))?;
    let bytes: [u8; 32] = bytes
        .try_into()
        .map_err(|_| CatalogError::BadKey("a public key is 32 bytes".into()))?;
    VerifyingKey::from_bytes(&bytes).map_err(|e| CatalogError::BadKey(e.to_string()))
}

fn signing_key(seed_b64: &str) -> Result<SigningKey, CatalogError> {
    let bytes = STANDARD
        .decode(seed_b64.trim())
        .map_err(|e| CatalogError::BadKey(e.to_string()))?;
    let seed: [u8; 32] = bytes
        .try_into()
        .map_err(|_| CatalogError::BadKey("a private key is a 32-byte seed".into()))?;
    Ok(SigningKey::from_bytes(&seed))
}

/// Signs `catalog` with a private key (base64 seed). Returns the base64 signature.
pub fn sign(catalog: &[u8], private_key: &str) -> Result<String, CatalogError> {
    Ok(STANDARD.encode(signing_key(private_key)?.sign(catalog).to_bytes()))
}

/// The public key (base64) of a private key (base64 seed).
pub fn public_key_of(private_key: &str) -> Result<String, CatalogError> {
    Ok(STANDARD.encode(signing_key(private_key)?.verifying_key().to_bytes()))
}

/// A private key (base64) from 32 random bytes.
pub fn private_key_from_seed(seed: [u8; 32]) -> String {
    STANDARD.encode(seed)
}

/// Builds `catalog.json` from a `drivers/` folder: every driver must load; they go sorted by id.
pub fn build(drivers_dir: &Path, version: &str) -> Result<Vec<u8>, CatalogError> {
    let mut files: Vec<_> = std::fs::read_dir(drivers_dir)
        .map_err(|e| CatalogError::Build(format!("{}: {e}", drivers_dir.display())))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            let n = p.file_name().unwrap_or_default().to_string_lossy();
            n.ends_with(".json") && !n.ends_with(".schema.json")
        })
        .collect();
    files.sort();
    let mut drivers = Vec::new();
    for f in files {
        let text = std::fs::read_to_string(&f)
            .map_err(|e| CatalogError::Build(format!("{}: {e}", f.display())))?;
        let mut value: serde_json::Value = serde_json::from_str(&text)?;
        Driver::from_value(value.clone())
            .map_err(|e| CatalogError::Build(format!("{}: {e}", f.display())))?;
        if let Some(obj) = value.as_object_mut() {
            obj.remove("$schema");
        }
        drivers.push(value);
    }
    let catalog = Catalog {
        format: CATALOG_FORMAT,
        version: version.to_string(),
        engine: ENGINE_VERSION,
        drivers,
    };
    let mut out = serde_json::to_vec_pretty(&catalog)?;
    out.push(b'\n');
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_and_verify() {
        let private = private_key_from_seed([7u8; 32]);
        let public = public_key_of(&private).unwrap();
        let other = public_key_of(&private_key_from_seed([8u8; 32])).unwrap();
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../drivers");
        let catalog = build(&dir, "9.9.9").unwrap();
        let sig = sign(&catalog, &private).unwrap();

        let c = verify(&catalog, &sig, &[other.clone(), public.clone()]).unwrap();
        assert_eq!(c.version, "9.9.9");
        assert!(!c.drivers.is_empty());
        assert!(c.drivers.iter().all(|d| d.get("$schema").is_none()));

        assert!(matches!(
            verify(&catalog, &sig, std::slice::from_ref(&other)),
            Err(CatalogError::Untrusted)
        ));
        let mut tampered = catalog.clone();
        tampered[10] ^= 1;
        assert!(matches!(
            verify(&tampered, &sig, &[public]),
            Err(CatalogError::Untrusted)
        ));
        assert!(matches!(
            verify(&catalog, &sig, &[]),
            Err(CatalogError::NoKeys)
        ));
    }

    #[test]
    fn keys_file() {
        assert_eq!(
            parse_keys("# comment\n\nAAA # old key\n BBB \n"),
            vec!["AAA", "BBB"]
        );
    }
}
