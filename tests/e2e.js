// End-to-end check: the real web/w2c.js talking to the real bridge and the
// example driver (Python or Rust). Needs Node.js 22+ (global WebSocket).
//
//   node tests/e2e.js <file with the bridge's stderr>
//
// tests/e2e.sh starts the bridge and runs this for you.

"use strict";

const fs = require("fs");
const path = require("path");
const assert = require("assert");

const log = fs.readFileSync(process.argv[2], "utf8");
const found = log.match(/http:\/\/\S+/);
assert.ok(found, "the bridge did not print its URL");
const url = new URL(found[0]);

// Keep every WebSocket the client opens, so the test can cut the connection.
const sockets = [];
globalThis.WebSocket = class extends WebSocket {
  constructor(...args) {
    super(...args);
    sockets.push(this);
  }
};

// Minimal browser globals, so w2c.js behaves as it would inside a page.
const store = {};
globalThis.location = { href: url.href, protocol: url.protocol, host: url.host };
globalThis.sessionStorage = {
  getItem: (key) => (key in store ? store[key] : null),
  setItem: (key, value) => {
    store[key] = value;
  },
};
globalThis.history = {
  replaceState: (_state, _title, cleaned) => {
    globalThis.cleanedUrl = cleaned;
  },
};

const w2c = require(path.join(__dirname, "..", "web", "w2c.js"));

async function main() {
  const methods = await w2c.ready;
  assert.deepStrictEqual(methods, ["add", "divide", "greet", "system_info"]);
  assert.strictEqual(globalThis.cleanedUrl, "/", "the token must be removed from the address bar");

  assert.match(await w2c.call("greet", "Ana"), /^Hello, Ana!/);
  assert.strictEqual(await w2c.call("add", 2, 40), 42);
  assert.strictEqual(await w2c.api.add(0.5, 0.25), 0.75);

  const info = await w2c.call("system_info"); // slow call: async in Python, a sleeping thread in Rust
  assert.ok(info && typeof info === "object");

  // An error in the driver becomes a rejected promise with its type and message.
  await assert.rejects(
    () => w2c.call("divide", 1, 0),
    (err) => err.name === "W2CError" && err.type === "ZeroDivisionError"
  );

  // Methods the driver did not expose are refused by the bridge itself.
  await assert.rejects(() => w2c.call("nope"), (err) => err.type === "MethodNotFound");

  // Wrong arguments reach the driver and come back as a TypeError.
  await assert.rejects(() => w2c.call("add", 1), (err) => err.type === "TypeError");

  // Concurrent calls keep their own results.
  const sums = await Promise.all([1, 2, 3, 4, 5].map((n) => w2c.call("add", n, n)));
  assert.deepStrictEqual(sums, [2, 4, 6, 8, 10]);

  // The connection drops: the client comes back by itself and keeps working.
  const lostCall = w2c.call("system_info"); // slow call, still running when the socket dies
  await new Promise((resolve) => setTimeout(resolve, 50));
  const reconnected = new Promise((resolve) => w2c.on("w2c:reconnected", resolve));
  const opened = sockets.length;
  sockets[opened - 1].close();
  await assert.rejects(lostCall, (err) => err.type === "ConnectionClosed");
  assert.strictEqual(w2c.state, "reconnecting");
  const waiting = w2c.call("add", 20, 22); // made while offline: waits for the new connection
  assert.deepStrictEqual(await reconnected, ["add", "divide", "greet", "system_info"]);
  assert.strictEqual(sockets.length, opened + 1);
  assert.strictEqual(w2c.state, "open");
  assert.strictEqual(await waiting, 42);
  assert.match(await w2c.call("greet", "Ana"), /^Hello, Ana!/);

  // Events pushed by the driver (also proves they still arrive after the reconnect).
  const tick = await new Promise((resolve) => w2c.on("tick", resolve));
  assert.match(tick.time, /^\d\d:\d\d:\d\d$/);

  console.log("e2e: all checks passed");
}

main().then(
  () => process.exit(0),
  (err) => {
    console.error("e2e: FAILED:", err);
    process.exit(1);
  }
);
