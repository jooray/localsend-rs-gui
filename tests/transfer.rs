//! Two engines in one process talk to each other over loopback, through the
//! real LocalSend protocol (HTTPS with certificate pinning, or plain HTTP):
//! files, folders and text are sent and the received bytes are compared.
//!
//! Multicast is switched off and each engine listens on an OS-chosen port, so
//! the test never touches the real LAN.

use localsend_gui::config::Config;
use localsend_gui::engine::{Answer, Device, Direction, Engine, Event, Options, Payload, TransferId, TransferState};
use localsend_gui::identity::Identity;
use std::path::Path;
use std::time::Duration;
use tokio::sync::mpsc::UnboundedReceiver;

struct Peer {
    engine: Engine,
    events: UnboundedReceiver<Event>,
    dir: tempfile::TempDir,
}

async fn peer(alias: &str, https: bool, pin: &str, trusted: Vec<localsend_gui::config::Trusted>) -> Peer {
    let dir = tempfile::tempdir().unwrap();
    let cfg = Config {
        alias: alias.into(),
        port: 0,
        download_dir: dir.path().join("downloads"),
        https,
        pin: pin.into(),
        trusted,
        ..Config::default()
    };
    std::fs::create_dir_all(&cfg.download_dir).unwrap();
    let (tx, events) = tokio::sync::mpsc::unbounded_channel();
    let engine = Engine::start(
        cfg,
        Identity::generate().unwrap(),
        // Not the real multicast port, and no announcements or subnet scans.
        Options { multicast_port: 0, announce: false, scan_subnets: false },
        tx,
    )
    .await
    .unwrap();
    Peer { engine, events, dir }
}

/// Reads events until `pick` returns something, or fails after 20 s.
async fn wait<T>(events: &mut UnboundedReceiver<Event>, mut pick: impl FnMut(&Event) -> Option<T>) -> T {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        let event = tokio::time::timeout_at(deadline, events.recv())
            .await
            .expect("timed out waiting for an event")
            .expect("event channel closed");
        if let Some(found) = pick(&event) {
            return found;
        }
    }
}

async fn final_state(events: &mut UnboundedReceiver<Event>, id: TransferId) -> TransferState {
    wait(events, |e| match e {
        Event::TransferState { id: i, state, .. } if *i == id && state.is_final() => Some(state.clone()),
        _ => None,
    })
    .await
}

async fn link(sender: &Peer, receiver: &Peer) -> Device {
    let host = format!("127.0.0.1:{}", receiver.engine.port());
    // One probe gives up after a moment, which a busy machine can exceed.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    loop {
        match sender.engine.add_host(&host).await {
            Ok(device) => return device,
            Err(e) => assert!(tokio::time::Instant::now() < deadline, "the sender does not find the receiver: {e}"),
        }
    }
}

async fn new_send(sender: &mut Peer, device: &Device, payload: Payload) -> TransferId {
    let id = sender.engine.send(&device.fingerprint, payload, None).unwrap();
    wait(&mut sender.events, |e| matches!(e, Event::TransferNew(i) if i.id == id && i.direction == Direction::Send).then_some(())).await;
    id
}

async fn accept_next(receiver: &mut Peer, answer: Answer) -> localsend_gui::engine::IncomingRequest {
    let request = wait(&mut receiver.events, |e| match e {
        Event::Request(r) => Some(r.clone()),
        _ => None,
    })
    .await;
    receiver.engine.answer(&request.id, answer);
    request
}

fn read(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap()
}

async fn file_transfer(https: bool) {
    let mut a = peer("Sender", https, "", vec![]).await;
    let mut b = peer("Receiver", https, "", vec![]).await;
    let device = link(&a, &b).await;
    assert_eq!(device.alias, "Receiver");
    assert_eq!(device.secure, https);

    // A file of a few megabytes with non-trivial content, plus a folder.
    let src = a.dir.path().join("src");
    std::fs::create_dir_all(src.join("album/2024")).unwrap();
    let big: Vec<u8> = (0..3_000_000u32).map(|i| (i.wrapping_mul(2654435761) >> 24) as u8).collect();
    std::fs::write(src.join("big.bin"), &big).unwrap();
    std::fs::write(src.join("album/a.txt"), "alpha").unwrap();
    std::fs::write(src.join("album/2024/b.txt"), "beta").unwrap();

    let id = new_send(&mut a, &device, Payload::Paths(vec![src.join("big.bin"), src.join("album")])).await;
    let request = accept_next(&mut b, Answer::Accept).await;
    assert_eq!(request.alias, "Sender");
    assert_eq!(request.files.len(), 3);
    assert_eq!(request.verified, https, "identity is proven only over TLS");

    assert_eq!(final_state(&mut a.events, id).await, TransferState::Done);
    let received = b.dir.path().join("downloads");
    assert_eq!(read(&received.join("big.bin")), big);
    assert_eq!(read(&received.join("album/a.txt")), b"alpha");
    assert_eq!(read(&received.join("album/2024/b.txt")), b"beta");
    a.engine.stop().await;
    b.engine.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sends_files_and_folders_over_https() {
    file_transfer(true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sends_files_and_folders_over_plain_http() {
    file_transfer(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sends_text_as_a_message_and_long_text_as_a_file() {
    let mut a = peer("Sender", true, "", vec![]).await;
    let mut b = peer("Receiver", true, "", vec![]).await;
    let device = link(&a, &b).await;

    let id = new_send(&mut a, &device, Payload::Text("hello from the test \u{1f600}".into())).await;
    let (alias, text) = wait(&mut b.events, |e| match e {
        Event::Message { alias, text } => Some((alias.clone(), text.clone())),
        _ => None,
    })
    .await;
    assert_eq!((alias.as_str(), text.as_str()), ("Sender", "hello from the test \u{1f600}"));
    assert_eq!(final_state(&mut a.events, id).await, TransferState::Done);

    // More than a message can carry: arrives as a text file after accepting.
    let long = "line\n".repeat(10_000);
    let id = new_send(&mut a, &device, Payload::Text(long.clone())).await;
    accept_next(&mut b, Answer::Accept).await;
    assert_eq!(final_state(&mut a.events, id).await, TransferState::Done);
    let files: Vec<_> = std::fs::read_dir(b.dir.path().join("downloads")).unwrap().collect();
    assert_eq!(files.len(), 1);
    assert_eq!(read(&files[0].as_ref().unwrap().path()), long.as_bytes());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_declined_transfer_saves_nothing() {
    let mut a = peer("Sender", true, "", vec![]).await;
    let mut b = peer("Receiver", true, "", vec![]).await;
    let device = link(&a, &b).await;
    let file = a.dir.path().join("secret.txt");
    std::fs::write(&file, "no").unwrap();

    let id = new_send(&mut a, &device, Payload::Paths(vec![file])).await;
    accept_next(&mut b, Answer::Decline).await;
    assert_eq!(final_state(&mut a.events, id).await, TransferState::Declined);
    assert_eq!(std::fs::read_dir(b.dir.path().join("downloads")).unwrap().count(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pin_is_required_and_checked() {
    let mut a = peer("Sender", true, "", vec![]).await;
    let mut b = peer("Receiver", true, "4711", vec![]).await;
    let device = link(&a, &b).await;
    let file = a.dir.path().join("pin.txt");
    std::fs::write(&file, "with pin").unwrap();

    let id = new_send(&mut a, &device, Payload::Paths(vec![file])).await;
    wait(&mut a.events, |e| matches!(e, Event::TransferState { state: TransferState::PinRequired { wrong: false }, .. }).then_some(())).await;
    a.engine.retry_with_pin(id, "0000".into());
    wait(&mut a.events, |e| matches!(e, Event::TransferState { state: TransferState::PinRequired { wrong: true }, .. }).then_some(())).await;
    a.engine.retry_with_pin(id, "4711".into());
    accept_next(&mut b, Answer::Accept).await;
    assert_eq!(final_state(&mut a.events, id).await, TransferState::Done);
    assert_eq!(read(&b.dir.path().join("downloads/pin.txt")), b"with pin");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_trusted_device_is_accepted_without_asking() {
    let mut a = peer("Sender", true, "", vec![]).await;
    let trusted = vec![localsend_gui::config::Trusted { fingerprint: a.engine.fingerprint().to_string(), alias: "Sender".into() }];
    let mut b = peer("Receiver", true, "", trusted).await;
    let device = link(&a, &b).await;
    let file = a.dir.path().join("auto.txt");
    std::fs::write(&file, "no prompt").unwrap();

    let id = new_send(&mut a, &device, Payload::Paths(vec![file])).await;
    assert_eq!(final_state(&mut a.events, id).await, TransferState::Done);
    assert_eq!(read(&b.dir.path().join("downloads/auto.txt")), b"no prompt");
    // No request was ever shown.
    while let Ok(event) = b.events.try_recv() {
        assert!(!matches!(event, Event::Request(_)));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_receiver_can_cancel() {
    let mut a = peer("Sender", true, "", vec![]).await;
    let mut b = peer("Receiver", true, "", vec![]).await;
    let device = link(&a, &b).await;
    // Big enough to still be running when the cancel arrives.
    let file = a.dir.path().join("huge.bin");
    // A sparse file: costs no disk space on the sender, and the cancel stops the rest.
    std::fs::File::create(&file).unwrap().set_len(600_000_000).unwrap();

    let id = new_send(&mut a, &device, Payload::Paths(vec![file])).await;
    // The transfer is announced (TransferNew) just before the request is shown.
    let mut receive_id = None;
    let request = wait(&mut b.events, |e| match e {
        Event::TransferNew(i) if i.direction == Direction::Receive => {
            receive_id = Some(i.id);
            None
        }
        Event::Request(r) => Some(r.clone()),
        _ => None,
    })
    .await;
    b.engine.answer(&request.id, Answer::Accept);
    let receive_id = receive_id.expect("receive transfer announced");
    wait(&mut b.events, |e| matches!(e, Event::Progress { done, .. } if *done > 0).then_some(())).await;
    b.engine.cancel(receive_id);
    assert_eq!(final_state(&mut a.events, id).await, TransferState::Cancelled);
}

/// The receive id and the request of the next transfer that asks at `peer`.
async fn next_request(peer: &mut Peer) -> (TransferId, localsend_gui::engine::IncomingRequest) {
    let mut id = None;
    let request = wait(&mut peer.events, |e| match e {
        Event::TransferNew(i) if i.direction == Direction::Receive => {
            id = Some(i.id);
            None
        }
        Event::Request(r) => Some(r.clone()),
        _ => None,
    })
    .await;
    (id.expect("receive transfer announced"), request)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn transfer_ids_are_not_reused_by_the_engine_of_the_next_restart() {
    // Saving the settings replaces the engine; the window keeps its list.
    let mut a = peer("Before", true, "", vec![]).await;
    let mut b = peer("After", true, "", vec![]).await;
    let to_b = link(&a, &b).await;
    let to_a = link(&b, &a).await;
    let first = new_send(&mut a, &to_b, Payload::Text("one".into())).await;
    let second = new_send(&mut b, &to_a, Payload::Text("two".into())).await;
    assert_ne!(first, second);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_transfer_can_be_cancelled_while_it_is_prepared() {
    let mut a = peer("Sender", true, "", vec![]).await;
    let mut b = peer("Receiver", true, "", vec![]).await;
    let device = link(&a, &b).await;
    let folder = a.dir.path().join("many");
    std::fs::create_dir_all(&folder).unwrap();
    for i in 0..500 {
        std::fs::write(folder.join(format!("{i}.txt")), "x").unwrap();
    }
    let id = a.engine.send(&device.fingerprint, Payload::Paths(vec![folder]), None).unwrap();
    a.engine.cancel(id);
    assert_eq!(final_state(&mut a.events, id).await, TransferState::Cancelled);
    tokio::time::sleep(Duration::from_millis(800)).await;
    while let Ok(event) = b.events.try_recv() {
        assert!(!matches!(event, Event::Request(_)), "the receiver was asked anyway");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stopping_ends_the_transfers_it_interrupts() {
    let mut a = peer("Sender", true, "", vec![]).await;
    let mut b = peer("Receiver", true, "", vec![]).await;
    let device = link(&a, &b).await;
    let file = a.dir.path().join("huge.bin");
    std::fs::File::create(&file).unwrap().set_len(600_000_000).unwrap();
    let sent = new_send(&mut a, &device, Payload::Paths(vec![file])).await;
    let (id, request) = next_request(&mut b).await;
    b.engine.answer(&request.id, Answer::Accept);
    wait(&mut b.events, |e| matches!(e, Event::Progress { done, .. } if *done > 0).then_some(())).await;
    b.engine.stop().await;
    assert_eq!(final_state(&mut b.events, id).await, TransferState::Cancelled);
    assert!(final_state(&mut a.events, sent).await.is_final());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stopping_withdraws_a_request_nobody_answered() {
    let mut a = peer("Sender", true, "", vec![]).await;
    let mut b = peer("Receiver", true, "", vec![]).await;
    let device = link(&a, &b).await;
    let file = a.dir.path().join("a.txt");
    std::fs::write(&file, "a").unwrap();
    new_send(&mut a, &device, Payload::Paths(vec![file])).await;
    let (id, request) = next_request(&mut b).await;
    b.engine.stop().await;
    assert_eq!(final_state(&mut b.events, id).await, TransferState::Cancelled);
    wait(&mut b.events, |e| matches!(e, Event::RequestWithdrawn(r) if *r == request.id).then_some(())).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_send_can_be_cancelled_after_its_engine_was_replaced() {
    let mut a = peer("Sender", true, "", vec![]).await;
    let mut b = peer("Receiver", true, "", vec![]).await;
    let device = link(&a, &b).await;
    let file = a.dir.path().join("a.txt");
    std::fs::write(&file, "a").unwrap();
    let sent = new_send(&mut a, &device, Payload::Paths(vec![file])).await;
    next_request(&mut b).await;
    a.engine.stop().await;
    a.engine.cancel(sent);
    assert_eq!(final_state(&mut a.events, sent).await, TransferState::Cancelled);
}
