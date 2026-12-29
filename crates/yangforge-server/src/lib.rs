//! yangforge HTTP server: the endpoint table of `ARCHITECTURE.md` section 9.2.
//!
//! The server holds one active schema generation and one configuration
//! datastore, swaps each only after a complete compile or Set, and streams
//! gNMI-shaped JSON over Server-Sent Events. It binds loopback by default.

#![forbid(unsafe_code)]

pub mod clock;
pub mod config;
pub mod error;
pub mod gnmi_json;
pub mod gnmi_request;
pub mod json_body;
pub mod routes;
pub mod runs;
pub mod security;
pub mod state;

pub use config::Config;
pub use routes::router;
pub use state::{AppState, ServerError};

use axum::Router;
use std::net::SocketAddr;

/// Builds the application state and serves HTTP until shutdown.
pub async fn run(config: Config) -> Result<(), ServerError> {
    let bind = config.bind;
    let port = config.port;
    let static_dir = config.static_dir.clone();
    let state = tokio::task::spawn_blocking(move || AppState::load(config))
        .await
        .map_err(|error| ServerError::Compile(format!("state load task failed: {error}")))??;
    clock::spawn_ticker(state.clone());
    let app: Router = router(state);
    let address = SocketAddr::new(bind, port);
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .map_err(|source| ServerError::Io {
            path: address.to_string(),
            source,
        })?;
    let local = listener.local_addr().map_err(|source| ServerError::Io {
        path: address.to_string(),
        source,
    })?;
    println!(
        "yangforge-server listening on http://{local} (static {}, transport sse-sim)",
        static_dir.display()
    );
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .map_err(|source| ServerError::Io {
            path: local.to_string(),
            source,
        })
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        let Ok(mut signal) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        else {
            std::future::pending::<()>().await;
            return;
        };
        signal.recv().await;
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
}

/// A blocking health probe used by the container healthcheck.
pub fn healthcheck(host: &str, port: u16) -> bool {
    use std::io::{Read, Write};
    let Ok(mut stream) = std::net::TcpStream::connect_timeout(
        &match format!("{host}:{port}").parse() {
            Ok(address) => address,
            Err(_) => return false,
        },
        std::time::Duration::from_secs(2),
    ) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
    let request =
        format!("GET /api/health HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\n\r\n");
    if stream.write_all(request.as_bytes()).is_err() {
        return false;
    }
    let mut buffer = [0u8; 512];
    match stream.read(&mut buffer) {
        Ok(count) => {
            let text = String::from_utf8_lossy(&buffer[..count]);
            text.starts_with("HTTP/1.1 200") || text.starts_with("HTTP/1.0 200")
        }
        Err(_) => false,
    }
}
