//! Verifies every YANG corpus expectation against the parser.

use clap::Parser;
use std::path::PathBuf;
use std::process::ExitCode;
use yangforge_fixtures::verify;

#[derive(Debug, Parser)]
#[command(
    name = "verify-yang",
    version,
    about = "Verify the yangforge YANG corpus against its expectations"
)]
struct Args {
    /// YANG root containing `corpus/` and `real/`.
    #[arg(long)]
    dir: PathBuf,
}

fn main() -> ExitCode {
    let args = Args::parse();
    match verify::verify(&args.dir) {
        Ok(summary) => {
            println!(
                "verify-yang: {} valid, {} invalid, {} real modules",
                summary.valid, summary.invalid, summary.real
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("verify-yang: {error}");
            ExitCode::FAILURE
        }
    }
}
