# W2C driver for Rust

Expose plain Rust functions to your web UI. The page calls them with
`await w2c.call("name", ...args)`; your program can push events back with `emit`.

## Quick start

`Cargo.toml`:

```toml
[dependencies]
w2c-rust = { git = "https://github.com/ThzTeam/W2C" }
# or, from a checkout of this repository:
# w2c-rust = { path = "path/to/W2C/drivers/rust" }
```

`src/main.rs`:

```rust
use w2c::{emit, json, Driver, Error};

fn divide(a: f64, b: f64) -> Result<f64, Error> {
    if b == 0.0 {
        return Err(Error::new("ZeroDivisionError", "division by zero"));
    }
    Ok(a / b)
}

fn main() {
    std::thread::spawn(|| loop {
        emit("tick", json!({ "n": 1 }));
        std::thread::sleep(std::time::Duration::from_secs(1));
    });

    Driver::new()
        .expose("greet", |name: String| format!("Hello, {name}!"))
        .expose("add", |a: f64, b: f64| a + b)
        .expose_try("divide", divide)
        .run();
}
```

Run it through the bridge:

```sh
cargo build --release
w2c run --web web -- ./target/release/my-app
```

## API

| Item | What it does |
| --- | --- |
| `Driver::new()` | Starts an empty driver. |
| `.expose(name, f)` | Exposes `f`, which returns a value. |
| `.expose_try(name, f)` | Exposes `f`, which returns a `Result`. `Err` rejects the page's promise. |
| `.workers(n)` | Calls that may run at once (default 16). |
| `.run()` | Serves calls until the bridge closes stdin. |
| `emit(event, data)` | Pushes an event to the page. Callable from any thread. |
| `Error::new(kind, message)` | An error with your own `type` (what `err.type` is in JavaScript). |

Functions take up to 8 arguments. Argument types must implement
`serde::Deserialize` and results `serde::Serialize`. On a closure, write the
argument types (`|name: String| ...`).

## Good to know

- **Never write to stdout** (`println!`). The bridge uses it for the protocol.
  Log with `eprintln!`.
- Functions are synchronous and run on a thread pool, so a slow call does not
  block the others.
- A panic inside a function does not crash the driver; the page gets an error of
  type `Panic`.
- Errors from `?` keep the name of their Rust type: a `ParseIntError` reaches
  the page with `err.type === "ParseIntError"`. A wrong number or type of
  arguments gives a `TypeError`.
- Exposing the same name twice panics at startup.

## Run the example

From the repository root:

```sh
w2c run --web examples/hello/web -- cargo run -q --manifest-path drivers/rust/Cargo.toml --example hello
```

## Develop

```sh
cargo fmt --manifest-path drivers/rust/Cargo.toml
cargo clippy --manifest-path drivers/rust/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path drivers/rust/Cargo.toml
```
