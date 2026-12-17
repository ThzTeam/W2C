/*!
 * w2c.js - browser client for W2C (Web to Code)
 *
 * Load it from the bridge (it is embedded there) or copy it into your project:
 *
 *   <script src="/w2c.js"></script>
 *   <script>
 *     const msg = await w2c.call("greet", "Ana");
 *     w2c.on("tick", (data) => console.log(data));
 *   </script>
 *
 * If the connection to the bridge drops, the client reconnects by itself (see
 * "Reconnection" in the README). Plain JavaScript, no dependencies, no build step.
 */
(function (root) {
  "use strict";

  var VERSION = "0.4.0";
  var TOKEN_PARAM = "w2c_token";
  var STORAGE_KEY = "w2c_token";

  /** Error returned by the native side (or by the connection itself). */
  function W2CError(message, type) {
    this.name = "W2CError";
    this.message = message;
    this.type = type || "Error";
    this.stack = new Error(message).stack;
  }
  W2CError.prototype = Object.create(Error.prototype);
  W2CError.prototype.constructor = W2CError;

  var listeners = new Map(); // event name -> Set of callbacks
  var pending = new Map(); // call id -> { resolve, reject }
  var nextId = 1;
  var socket = null;
  var methods = [];

  // "connecting" -> "open" -> "reconnecting" -> "open" ... or "closed" for good.
  var state = "connecting";
  var attempt = 0; // reconnect attempts since the last successful connection
  var timer = null;
  var lost = false; // an open connection was lost and has not come back yet
  var options = { retries: 20, minDelay: 250, maxDelay: 5000 };

  var ready;
  var readySettled;
  var readyResolve;
  var readyReject;

  /** (Re)creates the `ready` promise. Calls wait on it while we reconnect. */
  function makeReady() {
    readySettled = false;
    ready = new Promise(function (resolve, reject) {
      readyResolve = function (value) {
        readySettled = true;
        resolve(value);
      };
      readyReject = function (error) {
        readySettled = true;
        reject(error);
      };
    });
    // Callers that await `ready` still see a rejection; this only silences the
    // "unhandled rejection" warning when nobody is waiting yet.
    ready.catch(function () {});
  }
  makeReady();

  /** Reads the session token from the URL (once) and remembers it for reloads. */
  function readToken() {
    var token = null;
    try {
      var url = new URL(root.location.href);
      token = url.searchParams.get(TOKEN_PARAM);
      if (token) {
        try {
          root.sessionStorage.setItem(STORAGE_KEY, token);
        } catch (_) {}
        url.searchParams.delete(TOKEN_PARAM);
        root.history.replaceState(null, "", url.pathname + url.search + url.hash);
      }
    } catch (_) {}
    if (!token) {
      try {
        token = root.sessionStorage.getItem(STORAGE_KEY);
      } catch (_) {}
    }
    return token;
  }

  function dispatch(event, data) {
    var set = listeners.get(event);
    if (!set) return;
    set.forEach(function (fn) {
      try {
        fn(data);
      } catch (err) {
        console.error("[w2c] listener for '" + event + "' failed:", err);
      }
    });
  }

  function failAll(error) {
    var calls = Array.from(pending.values());
    pending.clear();
    calls.forEach(function (p) {
      p.reject(error);
    });
  }

  function clearTimer() {
    if (timer !== null) {
      root.clearTimeout(timer);
      timer = null;
    }
  }

  function onMessage(ev) {
    var msg;
    try {
      msg = JSON.parse(ev.data);
    } catch (_) {
      return;
    }

    if (msg.type === "ready") {
      methods = Array.isArray(msg.methods) ? msg.methods : [];
      readyResolve(methods.slice());
      dispatch("w2c:ready", methods.slice());
      if (lost) {
        lost = false;
        dispatch("w2c:reconnected", methods.slice());
      }
      return;
    }
    if (msg.type === "event") {
      dispatch(msg.event, msg.data);
      return;
    }

    var call = pending.get(msg.id);
    if (!call) return;
    pending.delete(msg.id);
    if (msg.error) {
      call.reject(new W2CError(msg.error.message, msg.error.type));
    } else {
      call.resolve(msg.result);
    }
  }

  /** Time to wait before reconnect attempt number `n` (1-based): exponential, capped, with jitter. */
  function backoff(n) {
    var base = Math.min(options.maxDelay, options.minDelay * Math.pow(2, n - 1));
    return Math.round(base * (0.8 + 0.4 * Math.random()));
  }

  /** Gives up for good: pending and future calls fail. */
  function finish(error, gaveUp) {
    clearTimer();
    var wasClosed = state === "closed";
    state = "closed";
    if (readySettled) makeReady();
    readyReject(error);
    if (!wasClosed) dispatch("w2c:close", { willReconnect: false });
    if (gaveUp) dispatch("w2c:failed", error);
  }

  /** The socket closed (or never managed to open). */
  function onDrop(opened) {
    socket = null;
    if (opened) {
      lost = true;
      // The driver may have run these calls already, so they are not retried.
      failAll(new W2CError("connection to the W2C bridge was lost", "ConnectionClosed"));
    }

    if (attempt >= options.retries) {
      finish(
        new W2CError("connection to the W2C bridge was closed", "ConnectionClosed"),
        options.retries > 0
      );
      return;
    }

    attempt += 1;
    var delay = backoff(attempt);
    state = "reconnecting";
    if (readySettled) makeReady(); // calls made from now on wait for the connection
    if (opened) dispatch("w2c:close", { willReconnect: true });
    dispatch("w2c:reconnecting", { attempt: attempt, delay: delay });
    timer = root.setTimeout(function () {
      timer = null;
      connect();
    }, delay);
  }

  function connect() {
    var token = readToken();
    if (!token) {
      finish(new W2CError("missing session token: open this page through `w2c run`", "AuthError"), false);
      return;
    }
    var opened = false;
    var scheme = root.location.protocol === "https:" ? "wss:" : "ws:";
    var ws = new WebSocket(scheme + "//" + root.location.host + "/ws?token=" + encodeURIComponent(token));
    socket = ws;
    ws.onopen = function () {
      if (socket !== ws) return;
      opened = true;
      attempt = 0;
      state = "open";
      dispatch("w2c:open", null);
    };
    ws.onmessage = function (ev) {
      if (socket === ws) onMessage(ev);
    };
    ws.onclose = function () {
      if (socket === ws) onDrop(opened);
    };
  }

  /**
   * Calls a native function exposed by the driver.
   * Resolves with its return value, rejects with a W2CError. While the client
   * is reconnecting, the call waits for the connection.
   */
  function call(method) {
    var args = Array.prototype.slice.call(arguments, 1);
    return ready.then(function () {
      return new Promise(function (resolve, reject) {
        if (!socket || socket.readyState !== 1) {
          reject(new W2CError("not connected to the W2C bridge", "ConnectionClosed"));
          return;
        }
        var id = nextId++;
        pending.set(id, { resolve: resolve, reject: reject });
        socket.send(JSON.stringify({ id: id, method: method, params: args }));
      });
    });
  }

  /** Subscribes to an event pushed by the driver. Returns an unsubscribe function. */
  function on(event, callback) {
    if (!listeners.has(event)) listeners.set(event, new Set());
    listeners.get(event).add(callback);
    return function () {
      off(event, callback);
    };
  }

  function off(event, callback) {
    var set = listeners.get(event);
    if (set) set.delete(callback);
  }

  /**
   * Connects again right now (after the client gave up, after `close()`, or to
   * skip the wait between attempts). Returns the `ready` promise.
   */
  function reconnect() {
    if (state === "open" || (socket && socket.readyState <= 1)) return ready;
    clearTimer();
    attempt = 0;
    if (readySettled) makeReady();
    state = "reconnecting";
    connect();
    return ready;
  }

  /** Closes the connection on purpose. The client does not reconnect until `reconnect()`. */
  function close() {
    clearTimer();
    var ws = socket;
    socket = null; // makes the socket's own close event a no-op
    if (ws) {
      try {
        ws.close();
      } catch (_) {}
    }
    failAll(new W2CError("the connection was closed by the page", "ConnectionClosed"));
    finish(new W2CError("the connection was closed by the page", "ConnectionClosed"), false);
  }

  /**
   * Tunes reconnection: `retries` (0 turns it off), `minDelay` and `maxDelay`
   * in milliseconds. Returns the current settings.
   */
  function configure(settings) {
    settings = settings || {};
    ["retries", "minDelay", "maxDelay"].forEach(function (key) {
      var value = settings[key];
      if (value === undefined) return;
      if (typeof value !== "number" || isNaN(value) || value < 0) {
        throw new TypeError("w2c.configure: " + key + " must be a number >= 0");
      }
      options[key] = value;
    });
    return { retries: options.retries, minDelay: options.minDelay, maxDelay: options.maxDelay };
  }

  /** Sugar: `await w2c.api.greet("Ana")` is the same as `w2c.call("greet", "Ana")`. */
  var api = new Proxy(
    {},
    {
      get: function (_target, name) {
        // Keep `await w2c.api` from being treated as a thenable.
        if (typeof name !== "string" || name === "then") return undefined;
        return function () {
          return call.apply(null, [name].concat(Array.prototype.slice.call(arguments)));
        };
      },
    }
  );

  var w2c = {
    version: VERSION,
    call: call,
    on: on,
    off: off,
    api: api,
    reconnect: reconnect,
    close: close,
    configure: configure,
    W2CError: W2CError,
    get ready() {
      return ready;
    },
    get state() {
      return state;
    },
    get methods() {
      return methods.slice();
    },
  };

  root.w2c = w2c;
  if (typeof module === "object" && module.exports) module.exports = w2c;

  // Come back as soon as the network or the tab does, instead of waiting out the delay.
  if (typeof root.addEventListener === "function") {
    root.addEventListener("online", function () {
      if (state === "reconnecting") reconnect();
    });
    if (root.document && typeof root.document.addEventListener === "function") {
      root.document.addEventListener("visibilitychange", function () {
        if (root.document.visibilityState === "visible" && state === "reconnecting") reconnect();
      });
    }
  }

  connect();
})(typeof window !== "undefined" ? window : globalThis);
