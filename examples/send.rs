//! Sends files to one device found on the network, without the window.
//!
//!     cargo run --release --example send -- "<device alias>" FILE...
//!
//! Waits up to 20 s for the device to be discovered, then sends and prints
//! the transfer's progress until the receiver accepts, declines or finishes.

use localsend_gui::config::Config;
use localsend_gui::engine::{Engine, Event, Options, Payload};
use localsend_gui::identity::Identity;
use std::path::PathBuf;
use std::time::Duration;

#[tokio::main]
async fn main() {
    let mut args = std::env::args().skip(1);
    let Some(alias) = args.next() else {
        eprintln!("usage: send <device alias> FILE...");
        std::process::exit(2);
    };
    let files: Vec<PathBuf> = args.map(PathBuf::from).collect();
    if files.is_empty() {
        eprintln!("usage: send <device alias> FILE...");
        std::process::exit(2);
    }

    let dir = tempfile::tempdir().unwrap();
    let cfg = Config {
        alias: "localsend-gui".into(),
        port: 53321,
        download_dir: dir.path().into(),
        ..Config::default()
    };
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let engine = Engine::start(cfg, Identity::generate().unwrap(), Options::default(), tx)
        .await
        .unwrap();

    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    let mut target = None;
    while let Ok(Some(event)) = tokio::time::timeout_at(deadline, rx.recv()).await {
        if let Event::Device(d) = event {
            println!("found: {} at {}", d.alias, d.host);
            if d.alias == alias {
                target = Some(d);
                break;
            }
        }
    }
    let Some(device) = target else {
        eprintln!("{alias} was not found");
        std::process::exit(1);
    };

    let id = engine
        .send(&device.fingerprint, Payload::Paths(files), None)
        .unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(180);
    while let Ok(Some(event)) = tokio::time::timeout_at(deadline, rx.recv()).await {
        if let Event::TransferState {
            id: i,
            state,
            detail,
        } = event
        {
            if i == id {
                println!("transfer: {state:?} {detail}");
                if state.is_final() {
                    break;
                }
            }
        }
    }
    engine.stop().await;
}
