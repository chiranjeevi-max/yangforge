//! Writes or checks the validator and diff goldens.

use clap::Parser;
use std::path::PathBuf;
use std::process::ExitCode;
use yangforge_fixtures::golden;

#[derive(Debug, Parser)]
#[command(name = "gen-golden", version, about = "Write or check the goldens")]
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
        golden::check(&args.out)
    } else {
        golden::generate(&args.out)
    };
    match result {
        Ok(count) => {
            println!(
                "gen-golden: {} {count} files at {}",
                if args.check { "checked" } else { "wrote" },
                args.out.display()
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("gen-golden: {error}");
            ExitCode::FAILURE
        }
    }
}
