<p align="center">
  <img src="assets/W2C.svg" alt="W2C (Web to Code)" width="380">
</p>

<p align="center">
  <img src="assets/Slogan.svg" alt="Connect the WEB with your favorite programming language" width="560">
</p>

[![CI (main)](https://github.com/ThzTeam/W2C/actions/workflows/ci-main.yml/badge.svg?branch=main&event=push)](https://github.com/ThzTeam/W2C/actions/workflows/ci-main.yml?query=branch%3Amain+event%3Apush)
[![CI (dev)](https://github.com/ThzTeam/W2C/actions/workflows/ci-dev.yml/badge.svg?branch=dev&event=push)](https://github.com/ThzTeam/W2C/actions/workflows/ci-dev.yml?query=branch%3Adev+event%3Apush)
[![Release](https://img.shields.io/github/v/release/ThzTeam/W2C?include_prereleases&label=release)](https://github.com/ThzTeam/W2C/releases)
[![License](https://img.shields.io/github/license/ThzTeam/W2C)](https://github.com/ThzTeam/W2C/blob/main/LICENSE)

**W2C (Web to Code)** lets you build your UI with plain HTML/CSS/JS and call native code (Python and Rust today; C, Go and others via drivers) with a single `await`. No Electron, no bundled browser.

```js
const greeting = await w2c.call("greet", "Ana");
w2c.on("tick", (data) => console.log(data));
```

```python
import w2c

@w2c.expose
def greet(name):
    return f"Hello, {name}!"

w2c.run()
```

> Status: early and experimental. The protocol may still change.

## How it works

```
 web page            bridge (Rust)                 driver
┌──────────┐  WS   ┌───────────────┐  stdin/stdout  ┌──────────────┐
│ w2c.js   │◄─────►│ w2c run       │◄──────────────►│ python main.py│
└──────────┘ token └───────────────┘  JSON lines    └──────────────┘
```

`w2c run` serves your web directory on `127.0.0.1`, starts the driver process and opens your browser. Messages from the page travel over a token-protected WebSocket and are relayed to the driver as one JSON object per line. Results and events travel back the same way.

## Install

Download the archive for your system from the [Releases](https://github.com/ThzTeam/W2C/releases) page, extract it and put `w2c` somewhere in your `PATH`.

| System | File | Native window |
| --- | --- | --- |
| Linux x86_64 or aarch64, any distribution | `w2c-vX.Y.Z-<arch>-linux-static.tar.gz` | no (browser tab) |
| Linux x86_64 or aarch64 | `w2c-vX.Y.Z-<arch>-linux-window.tar.gz` | yes, needs `libwebkit2gtk-4.1-0` |
| macOS, Intel (`x86_64`) or Apple Silicon (`aarch64`) | `w2c-vX.Y.Z-<arch>-macos.tar.gz` | yes |
| Windows 10/11, x86_64 | `w2c-vX.Y.Z-x86_64-windows.zip` | yes (WebView2) |
| FreeBSD x86_64 | `w2c-vX.Y.Z-x86_64-freebsd.tar.gz` | no (browser tab) |

Check the download with `sha256sum -c SHA256SUMS --ignore-missing` (the file is on the same page).

- **macOS:** the binaries are not signed yet. If Gatekeeper blocks it, run `xattr -d com.apple.quarantine ./w2c` once.
- **Windows:** SmartScreen may warn about an unsigned program; choose "More info" and then "Run anyway".
- **Other systems** (OpenBSD, NetBSD, ...): build from source, as below.

## Quick start

With a downloaded binary, use `w2c` instead of `./bridge/target/release/w2c` in the commands below. The Python example needs Python 3.8+. To build from source you also need Rust 1.92+ (`cargo`, install it with [rustup](https://rustup.rs)).

```sh
cargo build --release --manifest-path bridge/Cargo.toml

./bridge/target/release/w2c run \
  --web examples/hello/web \
  -- python3 examples/hello/main.py
```

Everything after `--` is the driver command. Useful flags: `--no-open` (print the URL instead of opening a browser), `--port <n>` (default: a free port) and `--window` (native window, see below).

## Native window

By default `w2c run` opens your page in a browser tab. Build with the `webview` feature to get a real application window instead, with no address bar and no browser tabs:

```sh
# Debian/Ubuntu, one time (Debian 12+ or Ubuntu 22.04+):
sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev pkg-config build-essential

cargo build --release --manifest-path bridge/Cargo.toml --features webview

./bridge/target/release/w2c run --window --title "Hello" \
  --web examples/hello/web \
  -- python3 examples/hello/main.py
```

Window flags: `--title <text>` (default `W2C`), `--width <px>` (default 1000) and `--height <px>` (default 700).

- Closing the window stops the driver, and the window closes by itself if the driver exits.
- Links to other sites open in your default browser, not inside the window.
- On Linux it uses WebKitGTK. At runtime users only need the `libwebkit2gtk-4.1-0` package, not the `-dev` ones. The macOS (WKWebView) and Windows (WebView2) backends come with the same crates but have not been tested in W2C yet.
- Without the feature, `--window` fails with a message telling you how to rebuild.

## Supported languages

Python and Rust are available today. The full list lives in [LANGUAGES.md](LANGUAGES.md), which is generated from each driver's `driver.json`. New drivers are welcome: see [CONTRIBUTING.md](CONTRIBUTING.md).

## Layout

```
assets/               Logo and slogan
bridge/               Rust CLI: HTTP + WebSocket server, driver supervisor
web/w2c.js            Browser client (embedded in the bridge, served at /w2c.js)
drivers/<language>/   One folder per driver (code, README and driver.json)
examples/             Working examples (hello: HTML + Python or Rust)
scripts/              Maintenance scripts (gen_languages.py, release.py)
tests/                End-to-end test (tests/e2e.sh) and w2c.js unit tests
.github/              CI, release workflows and Dependabot
LANGUAGES.md          Supported languages (generated, do not edit by hand)
CHANGELOG.md          What changed in each version
```

## JavaScript API

| Call | Description |
| --- | --- |
| `w2c.call(name, ...args)` | Calls an exposed function. Resolves with its return value. |
| `w2c.api.name(...args)` | Same thing, as sugar: `await w2c.api.greet("Ana")`. |
| `w2c.on(event, fn)` | Listens to an event pushed by the driver. Returns an unsubscribe function. |
| `w2c.ready` | Promise that resolves with the list of exposed method names. |
| `w2c.state` | `"connecting"`, `"open"`, `"reconnecting"` or `"closed"`. |
| `w2c.reconnect()` | Connects again right now (skips the wait, or revives a client that gave up). |
| `w2c.close()` | Closes the connection on purpose; no automatic reconnection until `reconnect()`. |
| `w2c.configure({ retries, minDelay, maxDelay })` | Tunes reconnection (see below). Returns the current settings. |

Errors raised by native code reject the promise with a `W2CError` that has `.type` (for example `"ZeroDivisionError"`) and `.message`.

### Reconnection

If the connection to the bridge drops (a network hiccup, the computer waking from sleep, ...), `w2c.js` reconnects by itself, waiting 250 ms, 500 ms, 1 s, 2 s... up to 5 s between attempts (with a little jitter), and tries again right away when the browser comes back online or the tab becomes visible again. It gives up after 20 attempts (about 85 seconds). Tune this with `w2c.configure({ retries, minDelay, maxDelay })`; `retries: 0` turns it off.

- Calls made while reconnecting **wait** for the connection, and fail with `ConnectionClosed` only if the client gives up.
- Calls that were **in flight** when the connection dropped are rejected with `ConnectionClosed` and are **not** sent again, because the driver may already have run them. Retry them yourself if they are safe to repeat.
- Events pushed while the page was disconnected are **not** replayed.
- If the bridge itself restarted, the old session token is no longer valid and the client cannot reconnect: reload the page (in `--window` mode, restart `w2c run`).

| Event | When |
| --- | --- |
| `w2c:open` | A connection was opened. |
| `w2c:ready` | The driver is ready; the data is the list of exposed methods (fires again after a reconnect, in case they changed). |
| `w2c:close` | An open connection was lost. The data is `{ willReconnect }`. |
| `w2c:reconnecting` | Another attempt is scheduled. The data is `{ attempt, delay }` (milliseconds). |
| `w2c:reconnected` | The connection is back and the driver is ready. |
| `w2c:failed` | The client gave up. |

## Python API

```python
@w2c.expose                 # exposed as "greet"
@w2c.expose("other_name")   # exposed under a custom name
async def ...               # async functions work too

w2c.emit("event", data)     # push an event to every page (any thread)
w2c.run()                   # blocks; serves calls until the bridge exits
```

Return values must be JSON serializable (dataclasses, sets, dates and paths are converted for you). Calls run on a thread pool, so slow functions do not block each other. `print()` goes to stderr.

## Rust API

```rust
use w2c::{emit, Driver, Error};

Driver::new()
    .expose("greet", |name: String| format!("Hello, {name}!"))   // returns a value
    .expose_try("divide", divide)                                // returns a Result
    .run();                                                      // blocks until the bridge exits

emit("event", data);                                             // push an event (any thread)
```

Arguments and results go through serde, calls run on a thread pool, and panics become errors instead of crashing the driver. `println!` is off limits (stdout is the protocol), use `eprintln!`. More in [drivers/rust/README.md](drivers/rust/README.md).

```sh
w2c run --web examples/hello/web -- cargo run -q --manifest-path drivers/rust/Cargo.toml --example hello
```

## Writing a driver in another language

A driver is any program that speaks newline-delimited JSON on stdin/stdout:

| Direction | Message |
| --- | --- |
| driver → bridge, first | `{"type":"ready","protocol":1,"methods":["greet"]}` |
| bridge → driver | `{"id":7,"method":"greet","params":["Ana"]}` |
| driver → bridge | `{"id":7,"result":"Hello, Ana!"}` |
| driver → bridge | `{"id":7,"error":{"type":"ValueError","message":"..."}}` |
| driver → bridge | `{"type":"event","event":"tick","data":{...}}` |

Rules: stdout carries protocol messages only (log to stderr), and the driver must exit when stdin closes.

## Security model

The bridge listens on `127.0.0.1` only. Each run generates a random 256-bit token that is passed to the page in the URL (the client strips it from the address bar right away). The WebSocket needs that token, the `Host` header must match the bridge's own address (this blocks DNS rebinding), and browser `Origin` headers from other sites are rejected. Only functions announced by the driver can be called.

This protects against other websites. It does not protect against other users on the same machine reading the process list, since the token is on the browser's command line. In `--window` mode there is no such leak: the address is handed to the webview inside the process.

## Ideas for next versions

- Page → driver events and streaming results
- Auto-reconnect in `w2c.js`
- Embedding the web assets into a single binary
- More drivers (C, Rust, Node)

## Contributing

Pull requests go to the `dev` branch, and new drivers are especially welcome. See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[MIT](LICENSE) © 2026 Thz Team
