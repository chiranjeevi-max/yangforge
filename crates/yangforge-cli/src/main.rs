//! yangforge command-line interface.
//!
//! Commands follow `ARCHITECTURE.md` section 9.3 and share exit codes:
//! 0 success, 1 usage/I/O/parse/compile, 2 findings or a blocked plan,
//! 3 refused, 4 a documented bound exceeded.

mod cmd;
mod output;

use clap::{Parser, Subcommand};
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Debug, Parser)]
#[command(
    name = "yangforge",
    version,
    about = "YANG 1.1 compiler, config_db validator, diff planner, and gNMI simulator"
)]
struct Cli {
    /// Emit JSON.
    #[arg(long, global = true)]
    json: bool,
    /// Suppress tables and summaries.
    #[arg(long, global = true)]
    quiet: bool,
    /// Accepted for scripts; output already avoids color when piped.
    #[arg(long = "no-color", global = true)]
    no_color: bool,
    /// Cap total input bytes; exit 4 when exceeded.
    #[arg(long = "max-bytes", global = true)]
    max_bytes: Option<usize>,
    /// Cap printed rows.
    #[arg(long, global = true)]
    limit: Option<usize>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Lex and parse modules, printing diagnostics with exact spans.
    Parse {
        /// Module files to parse.
        #[arg(required = true)]
        file: Vec<PathBuf>,
        /// Print the statement tree after the summary.
        #[arg(long)]
        ast: bool,
    },
    /// Compile YANG modules into a schema.
    Compile {
        /// Directories or files holding modules.
        #[arg(required = true)]
        dirs: Vec<PathBuf>,
        /// Enable a feature as `module:name`.
        #[arg(long = "feature")]
        feature: Vec<String>,
        /// Write a schema manifest for `tree`.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Print a subtree with types.
    Tree {
        /// Schema directory or `compile --out` manifest.
        schema: PathBuf,
        /// Display path to start at.
        #[arg(long)]
        path: Option<String>,
        /// Descend this many levels.
        #[arg(long, default_value_t = 2)]
        depth: usize,
    },
    /// Validate a config_db snapshot.
    Validate {
        /// Schema directory or manifest; repeat to combine.
        #[arg(long = "schema", required = true)]
        schema: Vec<PathBuf>,
        /// config_db snapshot.
        #[arg(long)]
        config: PathBuf,
        /// Promote unmapped tables and fields to errors.
        #[arg(long)]
        strict: bool,
        /// table, json, or markdown.
        #[arg(long, default_value = "table")]
        format: String,
        /// error or warning.
        #[arg(long = "fail-on", default_value = "error")]
        fail_on: String,
    },
    /// Plan the changes between two snapshots.
    Diff {
        /// Schema directory or manifest; repeat to combine.
        #[arg(long = "schema", required = true)]
        schema: Vec<PathBuf>,
        /// Snapshot before.
        #[arg(long)]
        before: PathBuf,
        /// Snapshot after.
        #[arg(long)]
        after: PathBuf,
        /// table, json, or markdown.
        #[arg(long, default_value = "table")]
        format: String,
        /// Report the replay proof.
        #[arg(long = "check-convergence")]
        check_convergence: bool,
    },
    /// Run one simulated gNMI Get.
    Get {
        /// Schema directory or manifest; repeat to combine.
        #[arg(long = "schema", required = true)]
        schema: Vec<PathBuf>,
        /// config_db snapshot or datastore manifest.
        #[arg(long)]
        datastore: PathBuf,
        /// gNMI path.
        #[arg(long)]
        path: String,
        /// config, state, all, or operational.
        #[arg(long = "type", default_value = "all")]
        read_type: String,
    },
    /// Apply an offline atomic Set.
    Set {
        /// Schema directory or manifest; repeat to combine.
        #[arg(long = "schema", required = true)]
        schema: Vec<PathBuf>,
        /// config_db snapshot or datastore manifest.
        #[arg(long)]
        datastore: PathBuf,
        /// JSON request with delete, replace, and update arrays.
        #[arg(long)]
        ops: PathBuf,
        /// Write the resulting datastore.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Produce a deterministic offline stream.
    Stream {
        /// Schema directory or manifest; repeat to combine.
        #[arg(long = "schema", required = true)]
        schema: Vec<PathBuf>,
        /// config_db snapshot or datastore manifest.
        #[arg(long)]
        datastore: PathBuf,
        /// gNMI path.
        #[arg(long)]
        path: String,
        /// on_change or sample.
        #[arg(long, default_value = "sample")]
        mode: String,
        /// Sample interval, such as 1s or 500ms.
        #[arg(long, default_value = "1s")]
        interval: String,
        /// Events to emit.
        #[arg(long, default_value_t = 20)]
        events: usize,
        /// Clock advance per on_change step.
        #[arg(long = "clock-step", default_value = "1s")]
        clock_step: String,
        /// Update operations applied at the first on_change step.
        #[arg(long)]
        ops: Option<PathBuf>,
    },
    /// Serve the HTTP API.
    Serve {
        /// Bind address.
        #[arg(long, default_value = "127.0.0.1")]
        bind: IpAddr,
        /// TCP port.
        #[arg(long, default_value_t = 4400)]
        port: u16,
        /// Vite production build directory.
        #[arg(long = "static-dir", default_value = "web/dist")]
        static_dir: PathBuf,
        /// Fixtures root.
        #[arg(long = "fixtures-root", default_value = "fixtures")]
        fixtures_root: PathBuf,
        /// Schema directory compiled at startup; repeat to combine.
        #[arg(long = "schema")]
        schema: Vec<PathBuf>,
        /// Initial config_db snapshot.
        #[arg(long)]
        datastore: Option<PathBuf>,
        /// Extra exact Host authority.
        #[arg(long = "allowed-host")]
        allowed_host: Vec<String>,
        /// Disable the automatic clock ticker.
        #[arg(long = "clock-manual")]
        clock_manual: bool,
        /// Ticks per wall interval in automatic mode.
        #[arg(long = "clock-rate", default_value_t = 1.0)]
        clock_rate: f64,
    },
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => {
            use clap::error::ErrorKind;
            if matches!(
                error.kind(),
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
            ) {
                let _ = error.print();
                return ExitCode::SUCCESS;
            }
            eprintln!("{error}");
            return ExitCode::from(1);
        }
    };
    let quiet = cli.quiet;
    let json = cli.json;
    let max_bytes = cli.max_bytes;
    let limit = cli.limit.unwrap_or(200);
    if let Err(failure) = dispatch(cli, json, quiet, max_bytes, limit) {
        if !failure.message.is_empty() {
            eprintln!("yangforge: {}", failure.message);
        }
        return ExitCode::from(failure.code);
    }
    ExitCode::SUCCESS
}

fn dispatch(
    cli: Cli,
    json: bool,
    quiet: bool,
    max_bytes: Option<usize>,
    limit: usize,
) -> Result<(), cmd::Failure> {
    let _ = cli.no_color;
    match cli.command {
        Command::Parse { file, ast } => {
            check_max_bytes(&file, max_bytes)?;
            cmd::parse::run(&file, ast, json, quiet)
        }
        Command::Compile { dirs, feature, out } => {
            check_max_bytes(&dirs, max_bytes)?;
            cmd::compile::run(&dirs, &feature, out.as_deref(), json, quiet)
        }
        Command::Tree {
            schema,
            path,
            depth,
        } => {
            check_max_bytes(std::slice::from_ref(&schema), max_bytes)?;
            cmd::tree::run(&schema, path.as_deref(), depth, json, quiet, limit)
        }
        Command::Validate {
            schema,
            config,
            strict,
            format,
            fail_on,
        } => {
            let format = if json {
                cmd::validate::Format::Json
            } else {
                cmd::validate::Format::parse(&format)
                    .ok_or_else(|| cmd::Failure::input(format!("unknown format `{format}`")))?
            };
            let fail_on = cmd::validate::FailOn::parse(&fail_on)
                .ok_or_else(|| cmd::Failure::input(format!("unknown --fail-on `{fail_on}`")))?;
            check_max_bytes(&schema, max_bytes)?;
            check_max_bytes(std::slice::from_ref(&config), max_bytes)?;
            cmd::validate::run(&schema, &config, strict, format, fail_on, quiet, limit)
        }
        Command::Diff {
            schema,
            before,
            after,
            format,
            check_convergence,
        } => {
            let format = if json {
                cmd::diff::Format::Json
            } else {
                cmd::diff::Format::parse(&format)
                    .ok_or_else(|| cmd::Failure::input(format!("unknown format `{format}`")))?
            };
            check_max_bytes(&schema, max_bytes)?;
            check_max_bytes(&[before.clone(), after.clone()], max_bytes)?;
            cmd::diff::run(
                &schema,
                &before,
                &after,
                format,
                check_convergence,
                quiet,
                limit,
            )
        }
        Command::Get {
            schema,
            datastore,
            path,
            read_type,
        } => {
            check_max_bytes(&schema, max_bytes)?;
            check_max_bytes(std::slice::from_ref(&datastore), max_bytes)?;
            cmd::get::run(&schema, &datastore, &path, &read_type, json, quiet, limit)
        }
        Command::Set {
            schema,
            datastore,
            ops,
            out,
        } => {
            check_max_bytes(&schema, max_bytes)?;
            check_max_bytes(&[datastore.clone(), ops.clone()], max_bytes)?;
            cmd::set::run(
                &schema,
                &datastore,
                &ops,
                out.as_deref(),
                json,
                quiet,
                limit,
            )
        }
        Command::Stream {
            schema,
            datastore,
            path,
            mode,
            interval,
            events,
            clock_step,
            ops,
        } => {
            let mode = yangforge_core::gnmi::Mode::parse(&mode)
                .filter(|mode| *mode != yangforge_core::gnmi::Mode::TargetDefined)
                .ok_or_else(|| cmd::Failure::input(format!("unknown mode `{mode}`")))?;
            let events = events.min(limit.max(1));
            check_max_bytes(&schema, max_bytes)?;
            check_max_bytes(std::slice::from_ref(&datastore), max_bytes)?;
            if let Some(ops) = &ops {
                check_max_bytes(std::slice::from_ref(ops), max_bytes)?;
            }
            cmd::stream::run(
                &schema,
                &datastore,
                &path,
                mode,
                &interval,
                events,
                &clock_step,
                ops.as_deref(),
                json,
            )
        }
        Command::Serve {
            bind,
            port,
            static_dir,
            fixtures_root,
            schema,
            datastore,
            allowed_host,
            clock_manual,
            clock_rate,
        } => {
            check_max_bytes(&schema, max_bytes)?;
            if let Some(datastore) = &datastore {
                check_max_bytes(std::slice::from_ref(datastore), max_bytes)?;
            }
            cmd::serve::run(
                bind,
                port,
                static_dir,
                fixtures_root,
                schema,
                datastore,
                allowed_host,
                clock_manual,
                clock_rate,
            )
        }
    }
}

fn check_max_bytes(paths: &[PathBuf], max_bytes: Option<usize>) -> Result<(), cmd::Failure> {
    let Some(max) = max_bytes else {
        return Ok(());
    };
    let mut total = 0usize;
    for path in paths {
        if path.is_file() {
            let len = std::fs::metadata(path)
                .map_err(|error| cmd::Failure::input(format!("{}: {error}", path.display())))?
                .len();
            total = total.saturating_add(usize::try_from(len).unwrap_or(usize::MAX));
        } else if let Ok(entries) = std::fs::read_dir(path) {
            for entry in entries.flatten() {
                let candidate = entry.path();
                if candidate.is_file()
                    && candidate
                        .extension()
                        .is_some_and(|extension| extension == "yang")
                    && let Ok(metadata) = candidate.metadata()
                {
                    total =
                        total.saturating_add(usize::try_from(metadata.len()).unwrap_or(usize::MAX));
                }
            }
        }
    }
    if total > max {
        return Err(cmd::Failure::limit(format!(
            "{total} input bytes exceed --max-bytes {max}"
        )));
    }
    Ok(())
}

/// The documented default bind address.
pub const DEFAULT_BIND: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
