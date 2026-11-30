//! yangforge HTTP server.
//!
//! The axum server, endpoint table, SSE streams, and static assets land with
//! slice S3. Slice S1 provides the workspace slot and the syntax layer that the
//! server will call.

use std::process::ExitCode;

fn main() -> ExitCode {
    eprintln!(
        "yangforge-server: the HTTP API lands with slice S3; \
         use `yangforge-cli parse` for the syntax layer"
    );
    ExitCode::SUCCESS
}
