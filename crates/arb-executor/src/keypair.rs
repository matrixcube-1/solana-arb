//! Keypair loader — Secure key loading from file or environment.
//!
//! G10: NEVER use Keypair::new() in production. Always load from:
//!   1. File path (e.g., ~/.config/solana/id.json)
//!   2. Environment variable SOLANA_KEYPAIR (path to the same JSON file)
//!
//! The actual Solana Keypair type requires the "solana" feature.
//! Without it, we validate the path/env and return the raw path.

use thiserror::Error;

#[derive(Error, Debug)]
pub enum KeypairError {
    #[error("Keypair file not found: {0}")]
    FileNotFound(String),
    #[error("SOLANA_KEYPAIR env not set and no file path provided")]
    NoKeySource,
    #[error("File read error: {0}")]
    ReadError(String),
}

/// Expand a leading `~` to the user's home directory when available.
fn expand_tilde(path: &str) -> String {
    if path.starts_with('~') {
        if let Some(home) = home_dir() {
            path.replacen('~', &home, 1)
        } else {
            path.to_string()
        }
    } else {
        path.to_string()
    }
}

/// Resolve the keypair path: expand ~ and check existence.
/// Returns the resolved absolute path.
pub fn load_keypair_path(config_path: &str) -> Result<String, KeypairError> {
    // Try env first. The variable holds a filesystem path (same semantics
    // as `config_path`). [AUDIT H2] It previously returned a decorative
    // "env:SOLANA_KEYPAIR(...)" string that no loader could open → signing
    // silently never worked when the path came from the environment.
    // [SYN-Y01] Also expand leading `~` on `SOLANA_KEYPAIR`.
    if let Ok(env_key) = std::env::var("SOLANA_KEYPAIR") {
        if !env_key.is_empty() {
            return Ok(expand_tilde(&env_key));
        }
    }

    // Expand ~ in path
    let expanded = expand_tilde(config_path);

    // Check file exists
    if !std::path::Path::new(&expanded).exists() {
        return Err(KeypairError::FileNotFound(expanded));
    }

    Ok(expanded)
}

fn home_dir() -> Option<String> {
    std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    // Serializes tests that mutate `SOLANA_KEYPAIR`: the process env is
    // shared across parallel test threads, so a `remove_var` in one test
    // can interleave with a `set_var` + read in another.
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn test_keypair_file_not_found() {
        let _guard = ENV_LOCK.lock().unwrap();
        std::env::remove_var("SOLANA_KEYPAIR");
        let err = load_keypair_path("/nonexistent/path/id.json").unwrap_err();
        assert!(matches!(err, KeypairError::FileNotFound(_)));
    }

    #[test]
    fn test_keypair_env_override() {
        let _guard = ENV_LOCK.lock().unwrap();
        // [AUDIT H2] The env var is a PATH: it must be returned verbatim
        // so `tx_compiler::real::load_keypair` can open the JSON file.
        // The previous "env:SOLANA_KEYPAIR(...)" decorative string could
        // never be opened → signing silently never worked via env.
        std::env::set_var("SOLANA_KEYPAIR", "/tmp/fake_keypair_for_test.json");
        let result = load_keypair_path("/any/path");
        assert!(result.is_ok());
        assert_eq!(result.unwrap(), "/tmp/fake_keypair_for_test.json");
        std::env::remove_var("SOLANA_KEYPAIR");
    }

    #[test]
    fn test_keypair_env_override_expands_tilde() {
        let _guard = ENV_LOCK.lock().unwrap();
        let expected_home = home_dir().expect("HOME or USERPROFILE set in test env");
        std::env::set_var("SOLANA_KEYPAIR", "~/.config/solana/id.json");
        let result = load_keypair_path("/any/path").unwrap();
        assert_eq!(result, format!("{expected_home}/.config/solana/id.json"));
        std::env::remove_var("SOLANA_KEYPAIR");
    }

    #[test]
    fn test_no_keypair_new_anywhere() {
        // Meta-test: verify the forbidden pattern doesn't appear in non-comment/non-test code
        let forbidden = ["Keypair", "::new()"].concat();
        let src_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        for entry in std::fs::read_dir(src_dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().map_or(false, |e| e == "rs") {
                let content = std::fs::read_to_string(&path).unwrap();
                let code_lines: Vec<&str> = content
                    .lines()
                    .filter(|l| {
                        let t = l.trim_start();
                        !t.starts_with("//") && !t.starts_with("///")
                            && !t.starts_with("#[test]") && !t.contains("forbidden")
                            && !t.contains("concat")
                    })
                    .collect();
                let code_only = code_lines.join("\n");
                assert!(
                    !code_only.contains(&forbidden),
                    "SECURITY AUDIT FAIL in {:?}",
                    path
                );
            }
        }
    }
}
