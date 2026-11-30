//! Verifies the binding manifests against the vendored SONiC modules.

use clap::Parser;
use std::path::PathBuf;
use std::process::ExitCode;
use yangforge_fixtures::golden;

#[derive(Debug, Parser)]
#[command(
    name = "verify-bindings",
    version,
    about = "Check binding manifests against the compiled SONiC schema"
)]
struct Args {
    /// Fixtures root containing `yang/` and `bindings/`.
    #[arg(long, default_value = "fixtures")]
    dir: PathBuf,
}

fn main() -> ExitCode {
    let args = Args::parse();
    let result = (|| {
        let schema = golden::compile_schema(&args.dir)?;
        let bindings = golden::load_bindings(&args.dir)?;
        let errors = bindings.check(&schema);
        if errors.is_empty() {
            Ok(bindings.bindings.len())
        } else {
            let messages: Vec<String> = errors.iter().map(ToString::to_string).collect();
            Err(yangforge_fixtures::FixtureError::Invalid(
                messages.join("\n"),
            ))
        }
    })();
    match result {
        Ok(count) => {
            println!("verify-bindings: {count} manifests checked against the schema");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("verify-bindings: {error}");
            ExitCode::FAILURE
        }
    }
}
