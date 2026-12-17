//! W2C driver for Rust: expose Rust functions to a web UI.
//!
//! Run your program through the W2C bridge (`w2c run`). The page calls your
//! functions with `await w2c.call("name", ...args)` and your program can push
//! events to the page with [`emit`].
//!
//! ```no_run
//! use w2c::Driver;
//!
//! fn main() {
//!     Driver::new()
//!         .expose("greet", |name: String| format!("Hello, {name}!"))
//!         .expose("add", |a: f64, b: f64| a + b)
//!         .run();
//! }
//! ```
//!
//! ```sh
//! w2c run --web web -- ./target/release/my-app
//! ```
//!
//! # Things to know
//!
//! * The bridge talks to your program through stdin and stdout, so **do not
//!   write to stdout** (`println!`). Use `eprintln!` for logs. A stray line that
//!   is not JSON is shown by the bridge on stderr, but it is better to avoid it.
//! * Functions are synchronous. Each call runs on a pool of worker threads
//!   (16 by default, see [`Driver::workers`]), so a slow call does not block the
//!   others.
//! * A function that panics does not crash the driver: the page receives an
//!   error of kind `Panic`.

mod driver;
mod error;
mod handler;

pub use driver::{emit, Driver};
pub use error::Error;
pub use handler::{Handler, TryHandler};

/// Re-exported so that most programs need no direct `serde_json` dependency.
pub use serde_json::{json, Value};

/// The version of this driver.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
