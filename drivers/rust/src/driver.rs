//! The driver loop: speaks the W2C protocol with the bridge on stdin/stdout.

use std::collections::BTreeMap;
use std::io::{self, BufRead, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::thread;

use serde::Serialize;
use serde_json::{json, Value};

use crate::error::Error;
use crate::handler::{BoxedHandler, Handler, TryHandler};

const PROTOCOL_VERSION: u32 = 1;
const DEFAULT_WORKERS: usize = 16;

/// Where protocol messages are written. Replies and events share one lock, so
/// two lines can never end up mixed together.
type Sink = Arc<Mutex<dyn Write + Send>>;
type Handlers = BTreeMap<String, BoxedHandler>;

struct Request {
    id: Value,
    method: String,
    params: Vec<Value>,
}

/// A request that cannot be run.
enum Rejected {
    /// Not something we can answer (no id to reply to): just log it.
    Ignore(String),
    /// Answer it with this error.
    Reply(Value, Error),
}

/// Builds the set of functions a web page can call, then serves them.
///
/// ```no_run
/// use w2c::{Driver, Error};
///
/// fn divide(a: f64, b: f64) -> Result<f64, Error> {
///     if b == 0.0 {
///         Err(Error::new("ZeroDivisionError", "division by zero"))
///     } else {
///         Ok(a / b)
///     }
/// }
///
/// Driver::new()
///     .expose("greet", |name: String| format!("Hello, {name}!"))
///     .expose_try("divide", divide)
///     .run();
/// ```
pub struct Driver {
    handlers: Handlers,
    workers: usize,
}

impl Default for Driver {
    fn default() -> Self {
        Self::new()
    }
}

impl Driver {
    /// A driver with nothing exposed yet.
    pub fn new() -> Self {
        Self {
            handlers: BTreeMap::new(),
            workers: DEFAULT_WORKERS,
        }
    }

    /// Exposes a function that always returns a value. The page calls it with
    /// `w2c.call(name, ...args)`.
    ///
    /// Arguments are decoded from the JSON array the page sends, so their types
    /// must implement `Deserialize` (annotate them on closures); the return
    /// value must implement `Serialize`.
    ///
    /// # Panics
    ///
    /// If `name` is already exposed.
    pub fn expose<F, Args>(mut self, name: &str, function: F) -> Self
    where
        F: Handler<Args>,
        Args: 'static,
    {
        self.insert(name, Box::new(move |params| function.invoke(params)));
        self
    }

    /// Like [`expose`](Driver::expose), for a function that returns a `Result`.
    /// An `Err` rejects the page's promise with an [`Error`].
    ///
    /// # Panics
    ///
    /// If `name` is already exposed.
    pub fn expose_try<F, Args>(mut self, name: &str, function: F) -> Self
    where
        F: TryHandler<Args>,
        Args: 'static,
    {
        self.insert(name, Box::new(move |params| function.invoke(params)));
        self
    }

    /// How many calls may run at the same time (default 16, minimum 1).
    pub fn workers(mut self, count: usize) -> Self {
        self.workers = count.max(1);
        self
    }

    /// Serves the exposed functions until the bridge closes stdin, then returns.
    pub fn run(self) {
        self.serve(io::stdin().lock(), Arc::clone(global_sink()));
    }

    fn insert(&mut self, name: &str, handler: BoxedHandler) {
        if self.handlers.insert(name.to_owned(), handler).is_some() {
            panic!("w2c: a function named {name:?} is already exposed");
        }
    }

    fn serve<R: BufRead>(self, input: R, sink: Sink) {
        let Driver { handlers, workers } = self;

        let methods: Vec<String> = handlers.keys().cloned().collect();
        send(
            &sink,
            &json!({ "type": "ready", "protocol": PROTOCOL_VERSION, "methods": methods }),
        );

        let handlers = Arc::new(handlers);
        let (jobs, queue) = mpsc::channel::<Request>();
        let queue = Arc::new(Mutex::new(queue));

        let pool: Vec<_> = (0..workers)
            .map(|index| {
                let handlers = Arc::clone(&handlers);
                let queue = Arc::clone(&queue);
                let sink = Arc::clone(&sink);
                thread::Builder::new()
                    .name(format!("w2c-worker-{index}"))
                    .spawn(move || loop {
                        // The lock is held only while waiting for the next job.
                        let next = queue.lock().unwrap_or_else(|e| e.into_inner()).recv();
                        match next {
                            Ok(request) => send(&sink, &process(&handlers, request)),
                            Err(_) => break, // the bridge closed stdin and the queue is drained
                        }
                    })
                    .expect("w2c: could not start a worker thread")
            })
            .collect();

        for line in input.lines() {
            let Ok(line) = line else { break };
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            match parse_request(line) {
                Ok(request) => {
                    if jobs.send(request).is_err() {
                        break;
                    }
                }
                Err(Rejected::Ignore(reason)) => {
                    eprintln!("w2c: ignoring a message from the bridge ({reason}): {line}");
                }
                Err(Rejected::Reply(id, error)) => send(&sink, &error_reply(&id, &error)),
            }
        }

        // Closing the queue lets the workers finish what is running and stop.
        drop(jobs);
        for worker in pool {
            let _ = worker.join();
        }
    }
}

/// Pushes an event to every connected page (`w2c.on(event, callback)` in JavaScript).
///
/// Safe to call from any thread. It does nothing useful before [`Driver::run`]
/// has started, because there is no page to receive it yet. If `data` cannot be
/// serialized, the problem is logged to stderr and nothing is sent.
pub fn emit<T: Serialize>(event: &str, data: T) {
    match serde_json::to_value(data) {
        Ok(data) => send(
            global_sink(),
            &json!({ "type": "event", "event": event, "data": data }),
        ),
        Err(err) => eprintln!("w2c: could not serialize the data of event {event:?}: {err}"),
    }
}

fn global_sink() -> &'static Sink {
    static SINK: OnceLock<Sink> = OnceLock::new();
    SINK.get_or_init(|| {
        let sink: Sink = Arc::new(Mutex::new(io::stdout()));
        sink
    })
}

/// Writes one JSON message as one line. A write error means the bridge is gone,
/// which the read loop notices on its own (stdin closes), so it is ignored here.
fn send(sink: &Sink, message: &Value) {
    let mut line = message.to_string();
    line.push('\n');
    let mut out = sink.lock().unwrap_or_else(|e| e.into_inner());
    if out.write_all(line.as_bytes()).is_ok() {
        let _ = out.flush();
    }
}

fn parse_request(line: &str) -> Result<Request, Rejected> {
    let value: Value = serde_json::from_str(line)
        .map_err(|err| Rejected::Ignore(format!("invalid JSON: {err}")))?;
    let id = value
        .get("id")
        .cloned()
        .ok_or_else(|| Rejected::Ignore("no id".to_owned()))?;

    let Some(method) = value.get("method").and_then(Value::as_str) else {
        return Err(Rejected::Reply(
            id,
            Error::new("BadRequest", "missing `method`"),
        ));
    };
    let params = match value.get("params") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => items.clone(),
        Some(_) => {
            return Err(Rejected::Reply(
                id,
                Error::new("BadRequest", "`params` must be an array"),
            ))
        }
    };

    Ok(Request {
        id,
        method: method.to_owned(),
        params,
    })
}

/// Runs one call and builds its reply. A panic inside the function is turned
/// into an error reply, so one bad call never takes a worker (or the driver) down.
fn process(handlers: &Handlers, request: Request) -> Value {
    let Request { id, method, params } = request;

    let outcome = match handlers.get(&method) {
        None => Err(Error::new(
            "MethodNotFound",
            format!("method not exposed: {method:?}"),
        )),
        Some(handler) => match catch_unwind(AssertUnwindSafe(|| handler(params))) {
            Ok(result) => result,
            Err(payload) => Err(Error::new("Panic", panic_message(payload.as_ref()))),
        },
    };

    match outcome {
        Ok(result) => json!({ "id": id, "result": result }),
        Err(error) => error_reply(&id, &error),
    }
}

fn error_reply(id: &Value, error: &Error) -> Value {
    json!({ "id": id, "error": { "type": error.kind(), "message": error.message() } })
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_owned()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "the function panicked".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::time::{Duration, Instant};

    /// A writer whose output the test can read back.
    #[derive(Clone, Default)]
    struct Capture(Arc<Mutex<Vec<u8>>>);

    impl Write for Capture {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// Feeds `input` lines to the driver and returns every message it wrote.
    fn session(driver: Driver, input: &str) -> Vec<Value> {
        let capture = Capture::default();
        let sink: Sink = Arc::new(Mutex::new(capture.clone()));
        driver.serve(Cursor::new(input.to_owned()), sink);
        let bytes = capture.0.lock().unwrap().clone();
        String::from_utf8(bytes)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).expect("every output line is JSON"))
            .collect()
    }

    fn call(id: u64, method: &str, params: Value) -> String {
        format!(
            "{}\n",
            json!({ "id": id, "method": method, "params": params })
        )
    }

    fn reply(messages: &[Value], id: u64) -> &Value {
        messages
            .iter()
            .find(|message| message["id"] == json!(id))
            .unwrap_or_else(|| panic!("no reply with id {id}: {messages:?}"))
    }

    fn demo() -> Driver {
        Driver::new()
            .expose("add", |a: f64, b: f64| a + b)
            .expose("greet", |name: String| format!("Hello, {name}!"))
            .expose("ping", || "pong")
            .expose_try("parse", |text: String| text.parse::<i64>())
    }

    #[test]
    fn announces_the_sorted_methods_first() {
        let messages = session(demo(), "");
        assert_eq!(
            messages[0],
            json!({
                "type": "ready",
                "protocol": 1,
                "methods": ["add", "greet", "parse", "ping"]
            })
        );
        assert_eq!(messages.len(), 1);
    }

    #[test]
    fn calls_functions_with_typed_arguments() {
        let input = call(1, "add", json!([2, 40])) + &call(2, "greet", json!(["Ana"]));
        let messages = session(demo(), &input);
        assert_eq!(reply(&messages, 1)["result"], json!(42.0));
        assert_eq!(reply(&messages, 2)["result"], json!("Hello, Ana!"));
    }

    #[test]
    fn supports_functions_without_arguments_and_missing_params() {
        let input = call(1, "ping", json!([])) + "{\"id\":2,\"method\":\"ping\"}\n";
        let messages = session(demo(), &input);
        assert_eq!(reply(&messages, 1)["result"], json!("pong"));
        assert_eq!(reply(&messages, 2)["result"], json!("pong"));
    }

    #[test]
    fn echoes_ids_of_any_json_type() {
        let input = "{\"id\":\"abc\",\"method\":\"ping\",\"params\":[]}\n";
        let messages = session(demo(), input);
        assert_eq!(messages[1]["id"], json!("abc"));
    }

    #[test]
    fn wrong_argument_count_is_a_type_error() {
        let messages = session(demo(), &call(1, "add", json!([1])));
        let error = &reply(&messages, 1)["error"];
        assert_eq!(error["type"], "TypeError");
        assert_eq!(error["message"], "expected 2 argument(s), got 1");
    }

    #[test]
    fn wrong_argument_type_is_a_type_error() {
        let messages = session(demo(), &call(1, "greet", json!([42])));
        let error = &reply(&messages, 1)["error"];
        assert_eq!(error["type"], "TypeError");
        assert!(error["message"]
            .as_str()
            .unwrap()
            .starts_with("argument 1:"));
    }

    #[test]
    fn unknown_method_is_reported() {
        let messages = session(demo(), &call(1, "nope", json!([])));
        assert_eq!(reply(&messages, 1)["error"]["type"], "MethodNotFound");
    }

    #[test]
    fn fallible_functions_report_their_error_type() {
        let input = call(1, "parse", json!(["12"])) + &call(2, "parse", json!(["x"]));
        let messages = session(demo(), &input);
        assert_eq!(reply(&messages, 1)["result"], json!(12));
        assert_eq!(reply(&messages, 2)["error"]["type"], "ParseIntError");
    }

    #[test]
    fn custom_errors_keep_their_kind() {
        let driver = Driver::new().expose_try("fail", || -> Result<(), Error> {
            Err(Error::new("ZeroDivisionError", "division by zero"))
        });
        let messages = session(driver, &call(1, "fail", json!([])));
        assert_eq!(
            reply(&messages, 1)["error"],
            json!({ "type": "ZeroDivisionError", "message": "division by zero" })
        );
    }

    #[test]
    fn a_panic_becomes_an_error_and_the_driver_keeps_working() {
        let driver = Driver::new()
            .workers(1)
            .expose("boom", || -> i32 { panic!("kaboom") })
            .expose("ping", || "pong");
        let input = call(1, "boom", json!([])) + &call(2, "ping", json!([]));
        let messages = session(driver, &input);
        assert_eq!(reply(&messages, 1)["error"]["type"], "Panic");
        assert_eq!(reply(&messages, 1)["error"]["message"], "kaboom");
        assert_eq!(reply(&messages, 2)["result"], json!("pong"));
    }

    #[test]
    fn params_must_be_an_array() {
        let input = "{\"id\":1,\"method\":\"ping\",\"params\":{\"a\":1}}\n";
        let messages = session(demo(), input);
        assert_eq!(reply(&messages, 1)["error"]["type"], "BadRequest");
    }

    #[test]
    fn garbage_lines_are_ignored() {
        let input =
            "not json\n\n[1,2]\n{\"method\":\"ping\"}\n".to_owned() + &call(1, "ping", json!([]));
        let messages = session(demo(), &input);
        assert_eq!(messages.len(), 2); // ready + the one valid call
        assert_eq!(reply(&messages, 1)["result"], json!("pong"));
    }

    #[test]
    fn calls_run_in_parallel() {
        let driver = Driver::new().expose("slow", || {
            thread::sleep(Duration::from_millis(400));
            true
        });
        let input =
            call(1, "slow", json!([])) + &call(2, "slow", json!([])) + &call(3, "slow", json!([]));
        let started = Instant::now();
        let messages = session(driver, &input);
        assert!(
            started.elapsed() < Duration::from_millis(1000),
            "calls ran one after another"
        );
        assert_eq!(messages.len(), 4);
    }

    #[test]
    fn pending_calls_finish_after_stdin_closes() {
        let driver = Driver::new().expose("slow", || {
            thread::sleep(Duration::from_millis(200));
            "done"
        });
        let messages = session(driver, &call(1, "slow", json!([])));
        assert_eq!(reply(&messages, 1)["result"], json!("done"));
    }

    #[test]
    #[should_panic(expected = "already exposed")]
    fn exposing_the_same_name_twice_panics() {
        let _ = Driver::new().expose("x", || 1).expose("x", || 2);
    }
}
