//! HTTP front door: static files, the embedded JS client and the `/ws` endpoint.
//!
//! Security model (the bridge only ever listens on 127.0.0.1):
//! * every request must carry a `Host` header for our own address, which
//!   blocks DNS-rebinding attacks;
//! * the WebSocket requires the one-time session token, compared in constant time;
//! * browsers always send `Origin` on WebSocket upgrades, so a page served by
//!   any other site is rejected even if it somehow learned the port.

use std::{collections::HashMap, path::PathBuf, sync::Arc};

use axum::{
    body::Body,
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Query, State,
    },
    http::{header, HeaderMap, Request, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use futures_util::{SinkExt, StreamExt};
use tower_http::services::ServeDir;

use crate::hub::Hub;

/// The browser client, embedded so `<script src="/w2c.js">` always works.
const CLIENT_JS: &str = include_str!("../../web/w2c.js");
const MAX_MESSAGE_BYTES: usize = 16 * 1024 * 1024;

pub struct App {
    pub hub: Arc<Hub>,
    pub token: String,
    /// Accepted `Host` values, e.g. `127.0.0.1:41234`.
    pub allowed_hosts: Vec<String>,
}

pub fn router(app: Arc<App>, web_dir: PathBuf) -> Router {
    Router::new()
        .route("/w2c.js", get(client_js))
        .route("/ws", get(ws_handler))
        .fallback_service(ServeDir::new(web_dir))
        .layer(middleware::from_fn_with_state(app.clone(), guard_host))
        .with_state(app)
}

async fn guard_host(State(app): State<Arc<App>>, req: Request<Body>, next: Next) -> Response {
    let host_ok = req
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .is_some_and(|h| app.allowed_hosts.iter().any(|a| a == h));
    if !host_ok {
        return (StatusCode::FORBIDDEN, "forbidden host").into_response();
    }
    next.run(req).await
}

async fn client_js() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        CLIENT_JS,
    )
}

async fn ws_handler(
    State(app): State<Arc<App>>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if let Some(origin) = headers.get(header::ORIGIN) {
        let origin_ok = origin
            .to_str()
            .is_ok_and(|o| app.allowed_hosts.iter().any(|h| o == format!("http://{h}")));
        if !origin_ok {
            return (StatusCode::FORBIDDEN, "forbidden origin").into_response();
        }
    }

    let token_ok = query
        .get("token")
        .is_some_and(|t| constant_time_eq(t.as_bytes(), app.token.as_bytes()));
    if !token_ok {
        return (StatusCode::UNAUTHORIZED, "invalid token").into_response();
    }

    ws.max_message_size(MAX_MESSAGE_BYTES)
        .on_upgrade(move |socket| client_loop(app, socket))
}

async fn client_loop(app: Arc<App>, socket: WebSocket) {
    let (mut sink, mut stream) = socket.split();
    let (client, mut outgoing) = app.hub.register_client();

    let writer = tokio::spawn(async move {
        while let Some(text) = outgoing.recv().await {
            if sink.send(Message::Text(text.into())).await.is_err() {
                break;
            }
        }
    });

    while let Some(Ok(msg)) = stream.next().await {
        match msg {
            Message::Text(text) => app.hub.handle_client_message(client, text.as_str()),
            Message::Close(_) => break,
            _ => {}
        }
    }

    app.hub.unregister_client(client);
    writer.abort();
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}
