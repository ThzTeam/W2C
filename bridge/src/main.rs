//! `w2c`: the W2C (Web to Code) bridge.
//!
//! Serves a web UI on 127.0.0.1, starts a driver process (Python, C, Rust, ...)
//! and relays JSON messages between the page (WebSocket) and the driver
//! (stdin/stdout). The UI opens in the browser, or in a native window when
//! built with `--features webview`.

mod hub;
mod server;
mod session;
#[cfg(feature = "webview")]
mod window;

use std::{path::PathBuf, process::Stdio};

use anyhow::{bail, Context, Result};
use clap::{Args, Parser, Subcommand};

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

    /// Open a native window instead of a browser tab (needs `--features webview`)
    #[arg(long, conflicts_with = "no_open")]
    window: bool,

    /// Window title
    #[arg(long, default_value = "W2C", requires = "window")]
    title: String,

    /// Window width in pixels
    #[arg(long, default_value_t = 1000, requires = "window")]
    width: u32,

    /// Window height in pixels
    #[arg(long, default_value_t = 700, requires = "window")]
    height: u32,

    /// Driver command, after `--` (for example: -- python3 main.py)
    #[arg(required = true, last = true, num_args = 1.., value_name = "COMMAND")]
    command: Vec<String>,
}

fn main() {
    let cli = Cli::parse();
    let result = match cli.command {
        Cmd::Run(args) => run(args),
    };
    let code = result.unwrap_or_else(|err| {
        eprintln!("w2c: error: {err:#}");
        1
    });
    std::process::exit(code);
}

fn run(args: RunArgs) -> Result<i32> {
    if !args.web.is_dir() {
        bail!("web directory not found: {}", args.web.display());
    }
    if args.window && !cfg!(feature = "webview") {
        bail!(
            "this build of w2c has no native window support; \
             rebuild with `cargo build --release --features webview`"
        );
    }

    // The runtime is built by hand (not with #[tokio::main]) because the native
    // window must own the main thread.
    let runtime = tokio::runtime::Runtime::new().context("failed to start the async runtime")?;
    let session = runtime.block_on(session::start(args.web.clone(), args.port, &args.command))?;
    eprintln!("w2c: serving {} at {}", args.web.display(), session.url);

    #[cfg(feature = "webview")]
    if args.window {
        return window::run(
            &runtime,
            session,
            window::WindowOptions {
                title: args.title,
                width: args.width,
                height: args.height,
            },
        );
    }

    if !args.no_open {
        open_browser(&session.url);
    }
    runtime.block_on(session.wait(std::future::pending()))
}

/// Opens `url` with the system's default browser.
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
