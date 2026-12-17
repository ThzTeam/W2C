// Unit tests for the reconnection logic of web/w2c.js, with a fake WebSocket
// and fake timers (no bridge needed). Needs Node.js 22+.
//
//   node --test tests/reconnect.test.js

"use strict";

const test = require("node:test");
const assert = require("node:assert");
const path = require("path");

const CLIENT = path.join(__dirname, "..", "web", "w2c.js");

/** A WebSocket the test drives by hand. */
class FakeSocket {
  static instances = [];

  constructor(url) {
    this.url = url;
    this.readyState = 0;
    this.sent = [];
    FakeSocket.instances.push(this);
  }

  send(text) {
    this.sent.push(JSON.parse(text));
  }

  close() {
    this.readyState = 3;
  }

  // What the test calls to play the part of the network and the bridge.
  accept() {
    this.readyState = 1;
    this.onopen();
  }

  serve(message) {
    this.onmessage({ data: JSON.stringify(message) });
  }

  ready(methods = ["add"]) {
    this.serve({ type: "ready", methods });
  }

  drop() {
    this.readyState = 3;
    this.onclose();
  }
}

const store = {};
const last = () => FakeSocket.instances[FakeSocket.instances.length - 1];
const flush = () => new Promise((resolve) => setImmediate(resolve));

/** Loads a fresh copy of w2c.js. Returns it with a log of every w2c: event. */
function load(t, { token = "secret" } = {}) {
  FakeSocket.instances = [];
  for (const key of Object.keys(store)) delete store[key];

  t.mock.timers.enable({ apis: ["setTimeout"] });
  t.mock.method(Math, "random", () => 0.5); // no jitter: delay = base

  globalThis.WebSocket = FakeSocket;
  globalThis.location = {
    href: token ? `http://127.0.0.1:9/?w2c_token=${token}` : "http://127.0.0.1:9/",
    protocol: "http:",
    host: "127.0.0.1:9",
  };
  globalThis.sessionStorage = {
    getItem: (key) => (key in store ? store[key] : null),
    setItem: (key, value) => {
      store[key] = value;
    },
  };
  globalThis.history = { replaceState() {} };

  delete require.cache[CLIENT];
  const w2c = require(CLIENT);

  const log = [];
  for (const name of ["open", "ready", "close", "reconnecting", "reconnected", "failed"]) {
    w2c.on(`w2c:${name}`, (data) => log.push([name, data]));
  }
  return { w2c, log };
}

const names = (log) => log.map(([name]) => name);

test("connects with the token and resolves ready", async (t) => {
  const { w2c } = load(t);
  assert.match(last().url, /^ws:\/\/127\.0\.0\.1:9\/ws\?token=secret$/);
  assert.strictEqual(w2c.state, "connecting");

  last().accept();
  last().ready(["add", "greet"]);
  assert.deepStrictEqual(await w2c.ready, ["add", "greet"]);
  assert.strictEqual(w2c.state, "open");
});

test("without a token it fails right away and never opens a socket", async (t) => {
  const { w2c } = load(t, { token: null });
  assert.strictEqual(FakeSocket.instances.length, 0);
  await assert.rejects(w2c.ready, (err) => err.type === "AuthError");
  assert.strictEqual(w2c.state, "closed");
});

test("reconnects after a drop, with a growing and capped delay", async (t) => {
  const { w2c, log } = load(t);
  last().accept();
  last().ready();
  await w2c.ready;

  last().drop();
  assert.strictEqual(w2c.state, "reconnecting");
  assert.strictEqual(FakeSocket.instances.length, 1, "it waits before trying again");

  // Each attempt fails before opening: 250, 500, 1000, 2000, 4000, then 5000 (the cap).
  const delays = [250, 500, 1000, 2000, 4000, 5000, 5000];
  for (const [index, delay] of delays.entries()) {
    t.mock.timers.tick(delay - 1);
    assert.strictEqual(FakeSocket.instances.length, 1 + index, `too early at attempt ${index + 1}`);
    t.mock.timers.tick(1);
    assert.strictEqual(FakeSocket.instances.length, 2 + index, `no attempt ${index + 1}`);
    last().drop(); // never opened
  }

  const waits = log.filter(([name]) => name === "reconnecting").map(([, data]) => data.delay);
  assert.deepStrictEqual(waits.slice(0, 7), delays);
});

test("a successful reconnect fires events, refreshes methods and resets the counter", async (t) => {
  const { w2c, log } = load(t);
  last().accept();
  last().ready(["add"]);
  await w2c.ready;

  last().drop();
  t.mock.timers.tick(250);
  last().accept();
  last().ready(["add", "greet"]);

  assert.deepStrictEqual(await w2c.ready, ["add", "greet"]);
  assert.deepStrictEqual(w2c.methods, ["add", "greet"]);
  assert.strictEqual(w2c.state, "open");
  assert.deepStrictEqual(names(log), [
    "open",
    "ready",
    "close",
    "reconnecting",
    "open",
    "ready",
    "reconnected",
  ]);
  assert.deepStrictEqual(log[2][1], { willReconnect: true });
  assert.deepStrictEqual(log[3][1], { attempt: 1, delay: 250 });

  // Counter reset: the next drop starts from the shortest delay again.
  last().drop();
  assert.deepStrictEqual(log[log.length - 1][1], { attempt: 1, delay: 250 });
});

test("failed attempts do not repeat the close event", async (t) => {
  const { w2c, log } = load(t);
  last().accept();
  last().ready();
  await w2c.ready;

  last().drop();
  for (const delay of [250, 500, 1000]) {
    t.mock.timers.tick(delay);
    last().drop();
  }
  assert.strictEqual(names(log).filter((n) => n === "close").length, 1);
  assert.strictEqual(names(log).filter((n) => n === "reconnecting").length, 4);
});

test("calls in flight are rejected and not sent again", async (t) => {
  const { w2c } = load(t);
  last().accept();
  last().ready();
  await w2c.ready;

  const inFlight = w2c.call("add", 1, 2);
  await flush();
  assert.strictEqual(last().sent.length, 1);

  const first = last();
  first.drop();
  await assert.rejects(inFlight, (err) => err.name === "W2CError" && err.type === "ConnectionClosed");

  t.mock.timers.tick(250);
  last().accept();
  last().ready();
  await flush();
  assert.strictEqual(last().sent.length, 0, "the old call must not be replayed");
});

test("a call made while reconnecting waits for the connection", async (t) => {
  const { w2c } = load(t);
  last().accept();
  last().ready();
  await w2c.ready;

  last().drop();
  const waiting = w2c.call("add", 20, 22);
  await flush();
  assert.strictEqual(FakeSocket.instances.length, 1, "nothing is sent while disconnected");

  t.mock.timers.tick(250);
  last().accept();
  last().ready();
  await flush();

  assert.strictEqual(last().sent.length, 1);
  const { id, method, params } = last().sent[0];
  assert.strictEqual(method, "add");
  assert.deepStrictEqual(params, [20, 22]);
  last().serve({ id, result: 42 });
  assert.strictEqual(await waiting, 42);
});

test("it gives up after `retries` attempts", async (t) => {
  const { w2c, log } = load(t);
  assert.deepStrictEqual(w2c.configure({ retries: 2 }), { retries: 2, minDelay: 250, maxDelay: 5000 });
  last().accept();
  last().ready();
  await w2c.ready;

  const waiting = w2c.call("add", 1, 2); // will wait, then fail
  await flush();
  last().serve({ id: last().sent[0].id, result: 3 });
  await waiting;

  last().drop();
  const queued = w2c.call("add", 1, 2);
  t.mock.timers.tick(250);
  last().drop();
  t.mock.timers.tick(500);
  last().drop();

  assert.strictEqual(w2c.state, "closed");
  assert.strictEqual(FakeSocket.instances.length, 3, "no third attempt");
  assert.deepStrictEqual(names(log).slice(-2), ["close", "failed"]);
  assert.deepStrictEqual(log[log.length - 2][1], { willReconnect: false });
  await assert.rejects(queued, (err) => err.type === "ConnectionClosed");
  await assert.rejects(w2c.call("add", 1, 2), (err) => err.type === "ConnectionClosed");
  await assert.rejects(w2c.ready, (err) => err.type === "ConnectionClosed");
});

test("retries: 0 turns reconnection off", async (t) => {
  const { w2c, log } = load(t);
  w2c.configure({ retries: 0 });
  last().accept();
  last().ready();
  await w2c.ready;

  last().drop();
  t.mock.timers.tick(60_000);
  assert.strictEqual(FakeSocket.instances.length, 1);
  assert.strictEqual(w2c.state, "closed");
  assert.deepStrictEqual(names(log).slice(-1), ["close"], "no `failed`: it was turned off, not given up");
});

test("configure rejects nonsense", (t) => {
  const { w2c } = load(t);
  assert.throws(() => w2c.configure({ retries: -1 }), TypeError);
  assert.throws(() => w2c.configure({ minDelay: "fast" }), TypeError);
});

test("reconnect() skips the wait, and brings the client back after giving up", async (t) => {
  const { w2c } = load(t);
  w2c.configure({ retries: 1 });
  last().accept();
  last().ready();
  await w2c.ready;

  last().drop();
  const manual = w2c.reconnect(); // does not wait the 250 ms
  assert.strictEqual(FakeSocket.instances.length, 2);
  last().drop(); // it failed; counter restarted, so one more try is allowed
  t.mock.timers.tick(250);
  last().drop(); // and that failed too: given up
  assert.strictEqual(w2c.state, "closed");
  await assert.rejects(manual, () => true).catch(() => {});

  const again = w2c.reconnect();
  last().accept();
  last().ready();
  await again;
  assert.strictEqual(w2c.state, "open");
});

test("reconnect() does nothing while connected or already connecting", async (t) => {
  const { w2c } = load(t);
  w2c.reconnect(); // first socket is still connecting
  assert.strictEqual(FakeSocket.instances.length, 1);
  last().accept();
  last().ready();
  await w2c.ready;
  w2c.reconnect();
  assert.strictEqual(FakeSocket.instances.length, 1);
});

test("close() is final: no reconnecting, pending calls fail", async (t) => {
  const { w2c, log } = load(t);
  last().accept();
  last().ready();
  await w2c.ready;

  const inFlight = w2c.call("add", 1, 2);
  await flush();
  const socket = last();
  w2c.close();
  socket.onclose(); // the browser reports the close afterwards; it must be ignored

  await assert.rejects(inFlight, (err) => err.type === "ConnectionClosed");
  t.mock.timers.tick(60_000);
  assert.strictEqual(FakeSocket.instances.length, 1);
  assert.strictEqual(w2c.state, "closed");
  assert.deepStrictEqual(log.filter(([n]) => n === "close"), [["close", { willReconnect: false }]]);
  assert.ok(!names(log).includes("failed"));

  // ...until the page asks for the connection again.
  const again = w2c.reconnect();
  last().accept();
  last().ready();
  await again;
  assert.strictEqual(w2c.state, "open");
});

test("events keep arriving after a reconnect", async (t) => {
  const { w2c } = load(t);
  const ticks = [];
  w2c.on("tick", (data) => ticks.push(data));
  last().accept();
  last().ready();
  await w2c.ready;

  last().serve({ type: "event", event: "tick", data: 1 });
  last().drop();
  t.mock.timers.tick(250);
  last().accept();
  last().ready();
  last().serve({ type: "event", event: "tick", data: 2 });
  assert.deepStrictEqual(ticks, [1, 2]);
});

test("a stale socket cannot disturb the current connection", async (t) => {
  const { w2c } = load(t);
  const old = last();
  old.accept();
  old.ready();
  await w2c.ready;

  old.drop();
  t.mock.timers.tick(250);
  last().accept();
  last().ready();

  old.onclose(); // late duplicate close from the first socket
  assert.strictEqual(w2c.state, "open");
  assert.strictEqual(FakeSocket.instances.length, 2);
});
