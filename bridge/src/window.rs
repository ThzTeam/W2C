//! Native window (wry + tao), compiled with `--features webview`.
//!
//! The web UI is still served by the bridge on 127.0.0.1; the window is just a
//! webview pointed at it. Closing the window ends the session (and so the
//! driver), and the window closes when the driver exits.

use anyhow::{Context, Result};
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    platform::run_return::EventLoopExtRunReturn,
    window::WindowBuilder,
};
use tokio::{runtime::Runtime, sync::oneshot};
use wry::WebViewBuilder;

use crate::session::Session;

pub struct WindowOptions {
    pub title: String,
    pub width: u32,
    pub height: u32,
}

enum UserEvent {
    SessionEnded,
}

/// Shows the window and blocks until the session is over. Must be called from
/// the main thread, because GTK and Cocoa only allow UI on it.
pub fn run(runtime: &Runtime, session: Session, options: WindowOptions) -> Result<i32> {
    let mut event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let window = WindowBuilder::new()
        .with_title(options.title)
        .with_inner_size(LogicalSize::new(
            f64::from(options.width),
            f64::from(options.height),
        ))
        .build(&event_loop)
        .context("failed to create the window")?;

    let origin = session.origin.clone();
    let builder = WebViewBuilder::new()
        .with_url(&session.url)
        // The UI lives on our own origin; anything else opens in the system browser.
        .with_navigation_handler(move |target| {
            let internal = target.starts_with(&origin)
                || target.starts_with("about:")
                || target.starts_with("blob:")
                || target.starts_with("data:");
            if !internal {
                crate::open_browser(&target);
            }
            internal
        });

    #[cfg(any(target_os = "windows", target_os = "macos"))]
    let _webview = builder
        .build(&window)
        .context("failed to create the webview")?;
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let _webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        let vbox = window
            .default_vbox()
            .context("the window has no GTK container")?;
        builder
            .build_gtk(vbox)
            .context("failed to create the webview (is WebKitGTK installed?)")?
    };

    // The session runs on the Tokio runtime; it tells the event loop when it ends.
    let (closed_tx, closed_rx) = oneshot::channel::<()>();
    let session_task = runtime.spawn(async move {
        let code = session.wait(window_closed(closed_rx)).await;
        let _ = proxy.send_event(UserEvent::SessionEnded);
        code
    });

    let mut closed_tx = Some(closed_tx);
    event_loop.run_return(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                if let Some(tx) = closed_tx.take() {
                    let _ = tx.send(());
                }
                *control_flow = ControlFlow::Exit;
            }
            Event::UserEvent(UserEvent::SessionEnded) => *control_flow = ControlFlow::Exit,
            _ => {}
        }
    });

    runtime
        .block_on(session_task)
        .context("session task failed")?
}

/// Completes when the window asks to close. If the sender is dropped without
/// sending (the session ended first), it never completes.
async fn window_closed(closed: oneshot::Receiver<()>) {
    if closed.await.is_err() {
        std::future::pending::<()>().await;
    }
}
