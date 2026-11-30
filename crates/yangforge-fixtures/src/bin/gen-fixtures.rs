//! Writes the generated fixture files or checks them byte for byte.

use clap::Parser;
use std::path::PathBuf;
use std::process::ExitCode;
use yangforge_fixtures::generate;

#[derive(Debug, Parser)]
#[command(
    name = "gen-fixtures",
    version,
    about = "Write or check the yangforge generated fixtures"
)]
struct Args {
    /// Fixtures root; `corpus.json` and `yang/stress` live under it.
    #[arg(long)]
    out: PathBuf,

    /// Compare the committed bytes instead of writing them.
    #[arg(long)]
    check: bool,
}

fn main() -> ExitCode {
    let args = Args::parse();
    let result = if args.check {
        generate::check(&args.out)
    } else {
        generate::generate(&args.out)
    };
    match result {
        Ok(summary) => {
            let verb = if args.check { "checked" } else { "wrote" };
            println!(
                "gen-fixtures: {verb} {} valid and {} invalid cases, {} real modules, {} generated files, {} bindings, {} snapshots, {} goldens at {}",
                summary.valid,
                summary.invalid,
                summary.real,
                summary.generated,
                summary.bindings,
                summary.snapshots,
                summary.goldens,
                args.out.display()
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("gen-fixtures: {error}");
            ExitCode::FAILURE
        }
    }
}
