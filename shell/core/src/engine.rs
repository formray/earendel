//! The model engine's address (the Swift app's EngineAddress, host/crates/address): the engine serves
//! Ollama's API on 127.0.0.1:11434 unless another program holds that port; then it binds the next free
//! one and records it in `<support>/engine-port`. Read at each use: the engine may have moved.

use std::path::Path;

pub const DEFAULT_PORT: u16 = 11434;
pub const PORT_FILE: &str = "engine-port";

fn parse(text: &str) -> Option<u16> {
    text.trim().parse::<u16>().ok().filter(|p| *p > 0)
}

/// `EARENDEL_ENGINE_PORT` (given), else the recorded port, else 11434.
pub fn port(given: Option<&str>, support: &Path) -> u16 {
    given
        .and_then(parse)
        .or_else(|| std::fs::read_to_string(support.join(PORT_FILE)).ok().as_deref().and_then(parse))
        .unwrap_or(DEFAULT_PORT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_given_port_wins_then_the_recorded_one_then_the_default() {
        let dir = std::env::temp_dir().join(format!("earendel-engine-port-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(port(None, &dir), 11434);
        std::fs::write(dir.join(PORT_FILE), "11435\n").unwrap();
        assert_eq!(port(None, &dir), 11435);
        assert_eq!(port(Some("11500"), &dir), 11500);
        assert_eq!(port(Some("nope"), &dir), 11435);
        std::fs::write(dir.join(PORT_FILE), "0").unwrap();
        assert_eq!(port(None, &dir), 11434);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
