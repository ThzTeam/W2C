//! `w2c`: the W2C (Web to Code) bridge.
//!
//! Serves a web UI on 127.0.0.1, starts a driver process (Python, C, Rust, ...)
//! and relays JSON messages between the page (WebSocket) and the driver
//! (stdin/stdout).

mod hub;
mod server;

use std::{path::PathBuf, process::Stdio, sync::Arc};

use anyhow::{bail, Context, Result};
use clap::{Args, Parser, Subcommand};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    process::Command,
    sync::mpsc,
};

use crate::{hub::Hub, server::App};

#[derive(Parser)]
#[command(
    name = "w2c",
    version,
    about = "W2C (Web to Code): connect any web UI to native code"
)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Serve a web UI and run a driver process connected to it
    Run(RunArgs),
}

#[derive(Args)]
struct RunArgs {
    /// Directory with the web UI (index.html and assets)
    #[arg(long, default_value = "web")]
    web: PathBuf,

    /// Port to listen on (0 picks a free one)
    #[arg(long, default_value_t = 0)]
    port: u16,

    /// Do not open the browser automatically
    #[arg(long)]
    no_open: bool,

    /// Driver command, after `--` (for example: -- python3 main.py)
    #[arg(required = true, last = true, num_args = 1.., value_name = "COMMAND")]
    command: Vec<String>,
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    let code = match cli.command {
        Cmd::Run(args) => match run(args).await {
            Ok(code) => code,
            Err(err) => {
                eprintln!("w2c: error: {err:#}");
                1
            }
        },
    };
    std::process::exit(code);
}

async fn run(args: RunArgs) -> Result<i32> {
    if !args.web.is_dir() {
        bail!("web directory not found: {}", args.web.display());
    }

    let listener = TcpListener::bind(("127.0.0.1", args.port))
        .await
        .context("failed to bind 127.0.0.1")?;
    let port = listener.local_addr()?.port();
    let token = new_token()?;

    let mut child = Command::new(&args.command[0])
        .args(&args.command[1..])
        .env("W2C", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .kill_on_drop(true)
        .spawn()
        .with_context(|| format!("failed to start driver `{}`", args.command[0]))?;
    let mut driver_in = child.stdin.take().context("driver stdin unavailable")?;
    let driver_out = child.stdout.take().context("driver stdout unavailable")?;

    let (to_driver, mut outgoing) = mpsc::unbounded_channel::<String>();
    let hub = Arc::new(Hub::new(to_driver));

    // hub -> driver stdin
    tokio::spawn(async move {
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

    let app = Arc::new(App {
        hub,
        token: token.clone(),
        allowed_hosts: vec![format!("127.0.0.1:{port}"), format!("localhost:{port}")],
    });
    let router = server::router(app, args.web.clone());

    let url = format!("http://127.0.0.1:{port}/?w2c_token={token}");
    eprintln!("w2c: serving {} at {url}", args.web.display());
    if !args.no_open {
        open_browser(&url);
    }

    tokio::select! {
        status = child.wait() => {
            let status = status?;
            eprintln!("w2c: driver exited ({status})");
            Ok(status.code().unwrap_or(1))
        }
        served = axum::serve(listener, router) => {
            served?;
            Ok(0)
        }
        _ = tokio::signal::ctrl_c() => {
            eprintln!("w2c: shutting down");
            Ok(0)
        }
    }
}

/// 256 random bits from the OS, hex encoded.
fn new_token() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)
        .map_err(|e| anyhow::anyhow!("failed to read OS randomness: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn open_browser(url: &str) {
    let mut cmd = if cfg!(target_os = "macos") {
        std::process::Command::new("open")
    } else if cfg!(target_os = "windows") {
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", "start", ""]);
        c
    } else {
        std::process::Command::new("xdg-open")
    };
    cmd.arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if cmd.spawn().is_err() {
        eprintln!("w2c: could not open a browser; open the URL above manually");
    }
}
