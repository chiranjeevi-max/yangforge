//! Writes or checks the config_db snapshots and diff pairs.

use clap::Parser;
use std::path::PathBuf;
use std::process::ExitCode;
use yangforge_fixtures::snapshots;

#[derive(Debug, Parser)]
#[command(
    name = "gen-config-db",
    version,
    about = "Write or check the config_db snapshots"
)]
struct Args {
    /// Fixtures root.
    #[arg(long)]
    out: PathBuf,

    /// Compare the committed bytes instead of writing them.
    #[arg(long)]
    check: bool,
}

fn main() -> ExitCode {
    let args = Args::parse();
    let result = if args.check {
        snapshots::check(&args.out)
    } else {
        snapshots::generate(&args.out)
    };
    match result {
        Ok(count) => {
            println!(
                "gen-config-db: {} {count} files at {}",
                if args.check { "checked" } else { "wrote" },
                args.out.display()
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("gen-config-db: {error}");
            ExitCode::FAILURE
        }
    }
}
