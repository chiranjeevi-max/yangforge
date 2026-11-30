//! Writes or checks the generated stress module.

use clap::Parser;
use std::path::PathBuf;
use std::process::ExitCode;
use yangforge_fixtures::corpus::{STRESS_PATH, stress_bytes};
use yangforge_fixtures::{FixtureError, read, write};

#[derive(Debug, Parser)]
#[command(
    name = "gen-schema",
    version,
    about = "Write or check the stress schema"
)]
struct Args {
    /// Fixtures root; the stress module lives under `yang/stress`.
    #[arg(long)]
    out: PathBuf,

    /// Compare the committed bytes instead of writing them.
    #[arg(long)]
    check: bool,
}

fn main() -> ExitCode {
    let args = Args::parse();
    let path = args.out.join(STRESS_PATH);
    let bytes = stress_bytes();
    let result = if args.check {
        match read(&path) {
            Ok(actual) if actual == bytes => Ok(bytes.len()),
            Ok(_) => Err(FixtureError::Mismatch(format!(
                "{}: bytes differ",
                path.display()
            ))),
            Err(error) => Err(error),
        }
    } else {
        write(&path, &bytes).map(|()| bytes.len())
    };
    match result {
        Ok(length) => {
            println!(
                "gen-schema: {} {} bytes",
                if args.check { "checked" } else { "wrote" },
                length
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("gen-schema: {error}");
            ExitCode::FAILURE
        }
    }
}
