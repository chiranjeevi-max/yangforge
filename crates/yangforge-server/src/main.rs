//! yangforge-server binary.

use clap::Parser;
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::process::ExitCode;
use yangforge_server::{Config, healthcheck, run};

#[derive(Debug, Parser)]
#[command(
    name = "yangforge-server",
    version,
    about = "yangforge schema, validation, diff, and gNMI simulation server"
)]
struct Args {
    /// Bind address.
    #[arg(long, default_value = "127.0.0.1")]
    bind: IpAddr,
    /// TCP port.
    #[arg(long, default_value_t = 4400)]
    port: u16,
    /// Vite production build directory.
    #[arg(long, default_value = "web/dist")]
    static_dir: PathBuf,
    /// Fixtures root; request load paths must resolve below it.
    #[arg(long, default_value = "fixtures")]
    fixtures_root: PathBuf,
    /// Extra root a request load path may resolve under.
    #[arg(long = "allow-path")]
    allow_paths: Vec<PathBuf>,
    /// Schema directory compiled at startup; repeat to combine directories.
    #[arg(long = "schema")]
    schema_dirs: Vec<PathBuf>,
    /// Initial config_db snapshot projected into the datastore.
    #[arg(long)]
    datastore: Option<PathBuf>,
    /// Extra exact Host authority, such as 127.0.0.1:4401.
    #[arg(long = "allowed-host")]
    allowed_hosts: Vec<String>,
    /// Disable the automatic ticker; advance with POST /api/gnmi/clock.
    #[arg(long)]
    clock_manual: bool,
    /// Ticks per wall interval in automatic mode.
    #[arg(long, default_value_t = 1.0)]
    clock_rate: f64,
    /// Override the retained validation or diff run count.
    #[arg(long)]
    max_retained_runs: Option<usize>,
    /// Probe /api/health on the loopback port and exit.
    #[arg(long, hide = true)]
    healthcheck: bool,
}

fn main() -> ExitCode {
    let args = Args::parse();
    if args.healthcheck {
        return if healthcheck("127.0.0.1", args.port) {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    let config = Config {
        bind: args.bind,
        port: args.port,
        static_dir: args.static_dir,
        fixtures_root: args.fixtures_root,
        allow_paths: args.allow_paths,
        schema_dirs: args.schema_dirs,
        datastore: args.datastore,
        allowed_hosts: args.allowed_hosts,
        clock_manual: args.clock_manual,
        clock_rate: args.clock_rate,
        max_retained_runs: args.max_retained_runs,
    };
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("yangforge-server: could not start the runtime: {error}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(run(config)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("yangforge-server: {error}");
            ExitCode::FAILURE
        }
    }
}

/// The default bind address for documentation and tests.
pub const DEFAULT_BIND: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
