//! Manual interoperability check against the official LocalSend app running
//! on this same machine: finds it, then sends it a text message.
//!
//!     cargo run --example interop
//!
//! Only devices on this machine's own addresses are ever contacted.

use localsend_gui::config::Config;
use localsend_gui::engine::{Engine, Event, Options, Payload};
use localsend_gui::identity::Identity;
use std::time::Duration;

#[tokio::main]
async fn main() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = Config { alias: "localsend-gui interop".into(), port: 53320, download_dir: dir.path().into(), ..Config::default() };
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    // Announce on multicast so the app finds us, but never scan the network.
    let options = Options { scan_subnets: false, ..Options::default() };
    let engine = Engine::start(cfg, Identity::generate().unwrap(), options, tx).await.unwrap();
    println!("listening on port {}", engine.port());

    let found = engine.add_host("127.0.0.1:53317").await;
    println!("direct probe of 127.0.0.1:53317: {found:?}");
    let Ok(device) = found else { return };

    // Did multicast find it as well (the app answers announcements)?
    let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
    while let Ok(Some(event)) = tokio::time::timeout_at(deadline, rx.recv()).await {
        if let Event::Device(d) = event {
            println!("heard device: {} at {} ({})", d.alias, d.host, if d.secure { "https" } else { "http" });
        }
    }

    let id = engine.send(&device.fingerprint, Payload::Text("Hello from localsend-gui (interop test)".into()), None).unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    while let Ok(Some(event)) = tokio::time::timeout_at(deadline, rx.recv()).await {
        match event {
            Event::TransferState { id: i, state, detail } if i == id => {
                println!("transfer: {state:?} {detail}");
                if state.is_final() {
                    break;
                }
            }
            Event::Request(r) => println!("incoming request from {}: {:?}", r.alias, r.files),
            _ => {}
        }
    }
    engine.cancel(id);
    engine.stop().await;
}
