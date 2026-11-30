//! `serve`: run the HTTP server.

use crate::cmd::Failure;
use std::net::IpAddr;
use std::path::PathBuf;
use yangforge_server::{Config, run as serve_server};

/// Runs `serve`.
// The nine parameters are the documented serve flags; they have no other caller shape.
#[allow(clippy::too_many_arguments)]
pub fn run(
    bind: IpAddr,
    port: u16,
    static_dir: PathBuf,
    fixtures_root: PathBuf,
    schema_dirs: Vec<PathBuf>,
    datastore: Option<PathBuf>,
    allowed_hosts: Vec<String>,
    clock_manual: bool,
    clock_rate: f64,
) -> Result<(), Failure> {
    let config = Config {
        bind,
        port,
        static_dir,
        fixtures_root,
        allow_paths: Vec::new(),
        schema_dirs,
        datastore,
        allowed_hosts,
        clock_manual,
        clock_rate,
        max_retained_runs: None,
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|error| Failure::input(format!("could not start the runtime: {error}")))?;
    runtime
        .block_on(serve_server(config))
        .map_err(|error| Failure::input(error.to_string()))
}
