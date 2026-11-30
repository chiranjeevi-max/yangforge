//! Lexes a generated statement stream for the peak-RSS measurement.

use clap::Parser;
use std::path::PathBuf;
use std::process::ExitCode;
use yangforge_core::Lexer;

#[derive(Debug, Parser)]
#[command(
    name = "lex-stress",
    version,
    about = "Lex a 2,000,000-statement file and print the token count"
)]
struct Args {
    /// File to read.
    #[arg(long)]
    file: Option<PathBuf>,

    /// Generate the file with this many `x;` statements instead of reading it.
    #[arg(long)]
    statements: Option<u64>,

    /// Where to write the generated file.
    #[arg(long)]
    out: Option<PathBuf>,
}

fn main() -> ExitCode {
    let args = Args::parse();
    let text = match (&args.statements, &args.out) {
        (Some(statements), Some(path)) => {
            let count = usize::try_from(*statements).unwrap_or(usize::MAX);
            let mut text = String::with_capacity(count.saturating_mul(2));
            for _ in 0..count {
                text.push_str("x;");
            }
            if let Err(error) = std::fs::write(path, text.as_bytes()) {
                eprintln!("lex-stress: {}: {error}", path.display());
                return ExitCode::FAILURE;
            }
            text
        }
        _ => {
            let Some(file) = &args.file else {
                eprintln!("lex-stress: --file or --statements with --out is required");
                return ExitCode::FAILURE;
            };
            match std::fs::read_to_string(file) {
                Ok(text) => text,
                Err(error) => {
                    eprintln!("lex-stress: {}: {error}", file.display());
                    return ExitCode::FAILURE;
                }
            }
        }
    };
    let mut lexer = Lexer::new(&text);
    let mut tokens = 0u64;
    loop {
        match lexer.next_token() {
            Ok(token) => {
                let eof = token.is_eof();
                tokens = tokens.saturating_add(1);
                if eof {
                    break;
                }
            }
            Err(error) => {
                eprintln!("lex-stress: {error:?}");
                return ExitCode::FAILURE;
            }
        }
    }
    println!("lex-stress: {} bytes, {tokens} tokens", text.len());
    ExitCode::SUCCESS
}
