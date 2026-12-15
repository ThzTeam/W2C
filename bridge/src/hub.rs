//! Message hub: routes calls from WebSocket clients to the driver process,
//! and routes results and events from the driver back to the clients.
//!
//! Wire format (newline-delimited JSON between bridge and driver):
//!
//! * bridge -> driver: `{"id": 7, "method": "greet", "params": ["Ana"]}`
//! * driver -> bridge: `{"type": "ready", "protocol": 1, "methods": ["greet"]}`
//! * driver -> bridge: `{"id": 7, "result": ...}` or `{"id": 7, "error": {"type": "...", "message": "..."}}`
//! * driver -> bridge: `{"type": "event", "event": "tick", "data": ...}`
//!
//! Clients speak the same shapes over the WebSocket. The bridge rewrites call
//! ids so several clients can share one driver without collisions.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use serde_json::{json, Value};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

pub type ClientId = u64;

struct Pending {
    client: ClientId,
    /// The id the client originally used; restored on the reply.
    id: Value,
}

#[derive(Default)]
struct State {
    next_client: ClientId,
    next_call: u64,
    clients: HashMap<ClientId, UnboundedSender<String>>,
    pending: HashMap<u64, Pending>,
    /// `None` until the driver announces itself with a `ready` message.
    methods: Option<Vec<String>>,
}

impl State {
    fn send(&self, client: ClientId, text: String) {
        if let Some(tx) = self.clients.get(&client) {
            let _ = tx.send(text);
        }
    }

    fn broadcast(&self, text: &str) {
        for tx in self.clients.values() {
            let _ = tx.send(text.to_owned());
        }
    }
}

pub struct Hub {
    state: Mutex<State>,
    to_driver: UnboundedSender<String>,
}

impl Hub {
    pub fn new(to_driver: UnboundedSender<String>) -> Self {
        Self {
            state: Mutex::new(State::default()),
            to_driver,
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // The lock is never held across an await point and never poisoned in
        // practice; recover the data anyway instead of panicking.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Registers a WebSocket client. The returned receiver yields the text
    /// frames that must be written to that client's socket.
    pub fn register_client(&self) -> (ClientId, UnboundedReceiver<String>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = self.lock();
        let id = st.next_client;
        st.next_client += 1;
        if let Some(methods) = &st.methods {
            let _ = tx.send(ready_message(methods));
        }
        st.clients.insert(id, tx);
        (id, rx)
    }

    pub fn unregister_client(&self, id: ClientId) {
        let mut st = self.lock();
        st.clients.remove(&id);
        st.pending.retain(|_, p| p.client != id);
    }

    /// Handles one text frame from a WebSocket client.
    pub fn handle_client_message(&self, client: ClientId, text: &str) {
        let Ok(req) = serde_json::from_str::<Value>(text) else {
            return self.reply(
                client,
                error_reply(Value::Null, "BadRequest", "invalid JSON"),
            );
        };
        let id = req.get("id").cloned().unwrap_or(Value::Null);

        let Some(method) = req.get("method").and_then(Value::as_str) else {
            return self.reply(client, error_reply(id, "BadRequest", "missing `method`"));
        };
        let params = match req.get("params") {
            None | Some(Value::Null) => json!([]),
            Some(p @ Value::Array(_)) => p.clone(),
            Some(_) => {
                return self.reply(
                    client,
                    error_reply(id, "BadRequest", "`params` must be an array"),
                )
            }
        };

        let mut st = self.lock();
        match &st.methods {
            None => {
                let msg = error_reply(id, "NotReady", "the driver is not ready yet");
                return st.send(client, msg);
            }
            Some(methods) if !methods.iter().any(|m| m == method) => {
                let msg = error_reply(
                    id,
                    "MethodNotFound",
                    &format!("method not exposed: {method:?}"),
                );
                return st.send(client, msg);
            }
            Some(_) => {}
        }

        let call_id = st.next_call;
        st.next_call += 1;
        st.pending.insert(call_id, Pending { client, id });
        drop(st);

        let line = json!({ "id": call_id, "method": method, "params": params }).to_string();
        let _ = self.to_driver.send(line);
    }

    /// Handles one line of the driver's stdout.
    pub fn handle_driver_line(&self, line: &str) {
        let line = line.trim();
        if line.is_empty() {
            return;
        }
        let Ok(msg) = serde_json::from_str::<Value>(line) else {
            // Not protocol traffic (a stray print, for example): keep it visible.
            eprintln!("[driver] {line}");
            return;
        };

        let mut st = self.lock();
        match msg.get("type").and_then(Value::as_str) {
            Some("ready") => {
                let methods: Vec<String> = msg
                    .get("methods")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .map(String::from)
                            .collect()
                    })
                    .unwrap_or_default();
                let text = ready_message(&methods);
                st.methods = Some(methods);
                st.broadcast(&text);
            }
            Some("event") => {
                if let Some(event) = msg.get("event").and_then(Value::as_str) {
                    let data = msg.get("data").cloned().unwrap_or(Value::Null);
                    st.broadcast(
                        &json!({ "type": "event", "event": event, "data": data }).to_string(),
                    );
                }
            }
            _ => {
                let Some(call_id) = msg.get("id").and_then(Value::as_u64) else {
                    eprintln!("[driver] {line}");
                    return;
                };
                // Unknown id: the client went away while the call was running.
                let Some(pending) = st.pending.remove(&call_id) else {
                    return;
                };
                let mut reply = json!({ "id": pending.id });
                match msg.get("error") {
                    Some(err) => reply["error"] = err.clone(),
                    None => reply["result"] = msg.get("result").cloned().unwrap_or(Value::Null),
                }
                st.send(pending.client, reply.to_string());
            }
        }
    }

    fn reply(&self, client: ClientId, text: String) {
        self.lock().send(client, text);
    }
}

fn ready_message(methods: &[String]) -> String {
    json!({ "type": "ready", "methods": methods }).to_string()
}

fn error_reply(id: Value, kind: &str, message: &str) -> String {
    json!({ "id": id, "error": { "type": kind, "message": message } }).to_string()
}
