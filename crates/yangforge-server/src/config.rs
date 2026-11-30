//! Configuration for the server and CLI `serve` command.

use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;

/// Runtime configuration.
#[derive(Debug, Clone)]
pub struct Config {
    /// Bind address.
    pub bind: IpAddr,
    /// TCP port.
    pub port: u16,
    /// Directory containing `index.html` and `assets`.
    pub static_dir: PathBuf,
    /// Fixtures root; every load path must resolve below it.
    pub fixtures_root: PathBuf,
    /// Extra roots a load path may resolve under.
    pub allow_paths: Vec<PathBuf>,
    /// Schema directories compiled at startup.
    pub schema_dirs: Vec<PathBuf>,
    /// A config_db snapshot used as the initial datastore.
    pub datastore: Option<PathBuf>,
    /// Extra exact `Host` authorities.
    pub allowed_hosts: Vec<String>,
    /// Replace the automatic ticker with explicit clock advances.
    pub clock_manual: bool,
    /// Ticks per wall interval in automatic mode.
    pub clock_rate: f64,
    /// Override for retained validation and diff runs.
    pub max_retained_runs: Option<usize>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            bind: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port: 4400,
            static_dir: PathBuf::from("web/dist"),
            fixtures_root: PathBuf::from("fixtures"),
            allow_paths: Vec::new(),
            schema_dirs: Vec::new(),
            datastore: None,
            allowed_hosts: Vec::new(),
            clock_manual: false,
            clock_rate: 1.0,
            max_retained_runs: None,
        }
    }
}

impl Config {
    /// Every exact `Host` authority accepted on this port.
    pub fn allowed_authorities(&self) -> Vec<String> {
        let mut hosts = vec![
            format!("127.0.0.1:{}", self.port),
            format!("localhost:{}", self.port),
            format!("server:{}", self.port),
        ];
        for host in &self.allowed_hosts {
            if !hosts.contains(host) {
                hosts.push(host.clone());
            }
        }
        hosts
    }

    /// Whether an authority is a loopback origin regardless of port.
    pub fn is_loopback_authority(authority: &str) -> bool {
        let host = match authority.rsplit_once(':') {
            Some((host, port)) if port.bytes().all(|byte| byte.is_ascii_digit()) => host,
            _ => authority,
        };
        matches!(host, "127.0.0.1" | "localhost" | "[::1]" | "::1")
    }
}
