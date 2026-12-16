//! A running bridge: the HTTP/WebSocket server plus the driver process.
//!
//! [`start`] brings everything up and returns a [`Session`]; [`Session::wait`]
//! blocks until the session is over and tears it down. Both the browser mode
//! and the native window mode are built on top of this.

use std::{future::Future, path::PathBuf, process::Stdio, sync::Arc, time::Duration};

use anyhow::{Context, Result};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    process::{Child, Command},
    sync::mpsc,
    task::JoinHandle,
};

use crate::{hub::Hub, server};

/// How long the driver gets to exit by itself once its stdin is closed.
const DRIVER_GRACE: Duration = Duration::from_secs(2);

pub struct Session {
    /// Where the web UI is served, including the one-time session token.
    pub url: String,
    /// Same address without the token, e.g. `http://127.0.0.1:41234`.
    #[cfg_attr(not(feature = "webview"), allow(dead_code))]
    pub origin: String,
    child: Child,
    server: JoinHandle<std::io::Result<()>>,
    driver_stdin: JoinHandle<()>,
}

/// Starts the server and the driver. Must run inside a Tokio runtime.
pub async fn start(web: PathBuf, port: u16, command: &[String]) -> Result<Session> {
    let listener = TcpListener::bind(("127.0.0.1", port))
        .await
        .context("failed to bind 127.0.0.1")?;
    let port = listener.local_addr()?.port();
    let token = new_token()?;

    let mut child = Command::new(&command[0])
        .args(&command[1..])
        .env("W2C", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .kill_on_drop(true)
        .spawn()
        .with_context(|| format!("failed to start driver `{}`", command[0]))?;
    let mut driver_in = child.stdin.take().context("driver stdin unavailable")?;
    let driver_out = child.stdout.take().context("driver stdout unavailable")?;

    let (to_driver, mut outgoing) = mpsc::unbounded_channel::<String>();
    let hub = Arc::new(Hub::new(to_driver));

    // hub -> driver stdin. Aborting this task drops the pipe, which tells the
    // driver to exit (the protocol says drivers quit when stdin closes).
    let driver_stdin = tokio::spawn(async move {
        while let Some(line) = outgoing.recv().await {
            let written = async {
                driver_in.write_all(line.as_bytes()).await?;
                driver_in.write_all(b"\n").await?;
                driver_in.flush().await
            }
            .await;
            if written.is_err() {
                break;
            }
        }
    });

    // driver stdout -> hub
    let reader_hub = Arc::clone(&hub);
    tokio::spawn(async move {
        let mut lines = BufReader::new(driver_out).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            reader_hub.handle_driver_line(&line);
        }
    });

    let app = Arc::new(server::App {
        hub,
        token: token.clone(),
        allowed_hosts: vec![format!("127.0.0.1:{port}"), format!("localhost:{port}")],
    });
    let router = server::router(app, web);
    let server = tokio::spawn(async move { axum::serve(listener, router).await });

    let origin = format!("http://127.0.0.1:{port}");
    Ok(Session {
        url: format!("{origin}/?w2c_token={token}"),
        origin,
        child,
        server,
        driver_stdin,
    })
}

impl Session {
    /// Waits until the session ends, then shuts everything down.
    ///
    /// It ends when the driver exits, the server stops, Ctrl-C arrives or the
    /// `stop` future completes (the native window uses that to report that it
    /// was closed). Returns the process exit code.
    pub async fn wait(mut self, stop: impl Future<Output = ()>) -> Result<i32> {
        let code = tokio::select! {
            status = self.child.wait() => {
                let status = status?;
                eprintln!("w2c: driver exited ({status})");
                status.code().unwrap_or(1)
            }
            served = &mut self.server => {
                served.context("server task failed")?.context("server error")?;
                0
            }
            _ = tokio::signal::ctrl_c() => {
                eprintln!("w2c: shutting down");
                0
            }
            _ = stop => {
                eprintln!("w2c: window closed");
                0
            }
        };

        self.shutdown().await;
        Ok(code)
    }

    /// Stops the server and asks the driver to exit by closing its stdin;
    /// anything still alive after a short grace period is killed on drop.
    async fn shutdown(mut self) {
        self.server.abort();
        self.driver_stdin.abort();
        let _ = tokio::time::timeout(DRIVER_GRACE, self.child.wait()).await;
    }
}

/// 256 random bits from the OS, hex encoded.
fn new_token() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)
        .map_err(|e| anyhow::anyhow!("failed to read OS randomness: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}
