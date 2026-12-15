/*!
 * w2c.js - browser client for W2C (Web to Code), v0.1.0
 *
 * Load it from the bridge (it is embedded there) or copy it into your project:
 *
 *   <script src="/w2c.js"></script>
 *   <script>
 *     const msg = await w2c.call("greet", "Ana");
 *     w2c.on("tick", (data) => console.log(data));
 *   </script>
 *
 * Plain JavaScript, no dependencies, no build step.
 */
(function (root) {
  "use strict";

  var VERSION = "0.1.0";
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
  var closed = false;
  var readyResolve;
  var readyReject;

  var ready = new Promise(function (resolve, reject) {
    readyResolve = resolve;
    readyReject = reject;
  });
  // Callers that await `ready` still see the rejection; this only silences
  // the "unhandled rejection" warning when nobody is waiting yet.
  ready.catch(function () {});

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
    pending.forEach(function (p) {
      p.reject(error);
    });
    pending.clear();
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

  function onClose() {
    closed = true;
    var error = new W2CError("connection to the W2C bridge was closed", "ConnectionClosed");
    readyReject(error);
    failAll(error);
    dispatch("w2c:close", null);
  }

  function connect() {
    var token = readToken();
    if (!token) {
      readyReject(
        new W2CError("missing session token: open this page through `w2c run`", "AuthError")
      );
      return;
    }
    var scheme = root.location.protocol === "https:" ? "wss:" : "ws:";
    socket = new WebSocket(scheme + "//" + root.location.host + "/ws?token=" + encodeURIComponent(token));
    socket.onopen = function () {
      dispatch("w2c:open", null);
    };
    socket.onmessage = onMessage;
    socket.onclose = onClose;
  }

  /**
   * Calls a native function exposed by the driver.
   * Resolves with its return value, rejects with a W2CError.
   */
  function call(method) {
    var args = Array.prototype.slice.call(arguments, 1);
    return ready.then(function () {
      return new Promise(function (resolve, reject) {
        if (closed || !socket || socket.readyState !== 1) {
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
    ready: ready,
    W2CError: W2CError,
    get methods() {
      return methods.slice();
    },
  };

  root.w2c = w2c;
  if (typeof module === "object" && module.exports) module.exports = w2c;

  connect();
})(typeof window !== "undefined" ? window : globalThis);
