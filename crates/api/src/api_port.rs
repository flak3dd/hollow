//! The loopback port `hollow-api` is bound to, written under the data directory
//! so `hollow-mcp` can find it without assuming port 8787.
//!
//! The file holds only the port number. The bearer token stays in `api.token`.

use std::path::{Path, PathBuf};

/// `<data_root>/api.port`
pub fn port_path(data_root: &Path) -> PathBuf {
    data_root.join("api.port")
}

/// Atomically replace the port file with `port`.
pub fn write_port(data_root: &Path, port: u16) -> std::io::Result<()> {
    let path = port_path(data_root);
    let tmp = data_root.join(format!(".api.port.{}.tmp", std::process::id()));
    std::fs::write(&tmp, format!("{port}\n"))?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

/// Read a previously written port, if the file exists and parses.
pub fn read_port(data_root: &Path) -> Option<u16> {
    let raw = std::fs::read_to_string(port_path(data_root)).ok()?;
    raw.trim().parse().ok().filter(|p| *p != 0)
}

/// Remove the port file. Missing is fine (the API may never have started).
pub fn clear_port(data_root: &Path) {
    let _ = std::fs::remove_file(port_path(data_root));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_file_round_trips_and_clears() {
        let dir = std::env::temp_dir().join(format!("hollow-api-port-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        write_port(&dir, 19876).unwrap();
        assert_eq!(read_port(&dir), Some(19876));
        clear_port(&dir);
        assert_eq!(read_port(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
