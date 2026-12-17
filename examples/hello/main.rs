//! W2C hello example (Rust): a few functions exposed to the web UI in ./web.
//!
//! Run it from the repository root:
//!
//!   w2c run --web examples/hello/web -- \
//!       cargo run -q --manifest-path drivers/rust/Cargo.toml --example hello

use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use w2c::{emit, json, Driver, Error, Value};

fn greet(name: String) -> String {
    format!(
        "Hello, {name}! Greetings from Rust on {}.",
        std::env::consts::OS
    )
}

fn add(a: f64, b: f64) -> f64 {
    a + b
}

// Returning `Err` makes the page's promise reject, with the kind and message below.
fn divide(a: f64, b: f64) -> Result<f64, Error> {
    if b == 0.0 {
        return Err(Error::new("ZeroDivisionError", "division by zero"));
    }
    Ok(a / b)
}

fn system_info() -> Value {
    // Stands in for slow I/O. Other calls keep running meanwhile.
    thread::sleep(Duration::from_millis(300));
    json!({
        "language": format!("Rust (w2c {})", w2c::VERSION),
        "system": std::env::consts::OS,
        "machine": std::env::consts::ARCH,
    })
}

/// Current UTC time as HH:MM:SS (std only, no time crate needed).
fn clock() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!(
        "{:02}:{:02}:{:02}",
        secs / 3600 % 24,
        secs / 60 % 60,
        secs % 60
    )
}

fn main() {
    // Pushes an event to the page every second, from a plain thread.
    thread::spawn(|| loop {
        emit("tick", json!({ "time": clock() }));
        thread::sleep(Duration::from_secs(1));
    });

    Driver::new()
        .expose("greet", greet)
        .expose("add", add)
        .expose_try("divide", divide)
        .expose("system_info", system_info)
        .run();
}
