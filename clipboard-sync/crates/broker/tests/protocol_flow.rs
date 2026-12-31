use palmforge_clipboard_protocol::{
    read_frame, write_frame, ClientInfo, ClientMessage, Entry, ServerMessage, PROTOCOL_VERSION,
};
use palmforge_clipboard_broker::BrokerServer;
use std::collections::BTreeMap;
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

static NEXT_TEST_FILE: AtomicU64 = AtomicU64::new(1);

struct TestClient {
    stream: TcpStream,
}

impl TestClient {
    fn connect(addr: std::net::SocketAddr) -> Self {
        let stream = TcpStream::connect(addr).expect("connect broker");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        Self { stream }
    }

    fn send(&mut self, message: &ClientMessage) {
        write_frame(&mut self.stream, message).expect("send frame");
    }

    fn read(&mut self) -> ServerMessage {
        read_frame(&mut self.stream).expect("read frame")
    }
}

fn test_state_path(label: &str) -> PathBuf {
    let number = NEXT_TEST_FILE.fetch_add(1, Ordering::Relaxed);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "palmforge-clipboard-{label}-{}-{stamp}-{number}.json",
        std::process::id()
    ))
}

fn entry(id: &str, data: &str) -> Entry {
    Entry {
        id: id.into(),
        kind: "text".into(),
        mime: "text/plain".into(),
        encoding: "utf8".into(),
        data: data.into(),
        meta: BTreeMap::new(),
        origin_id: "untrusted-client-value".into(),
        origin_name: "untrusted".into(),
        created_at: 42,
    }
}

fn hello(room: &str, client_id: &str, name: &str, history: Vec<Entry>) -> ClientMessage {
    ClientMessage::Hello {
        protocol: PROTOCOL_VERSION,
        room: room.into(),
        client_id: client_id.into(),
        device_name: name.into(),
        platform: "test".into(),
        history,
    }
}

fn start_broker(data_path: PathBuf) -> (BrokerServer, std::net::SocketAddr) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind test broker");
    let server = BrokerServer::start(listener, data_path).expect("start broker");
    let addr = server.local_addr();
    (server, addr)
}

fn take_snapshot(client: &mut TestClient) -> (u64, Vec<Entry>, Vec<ClientInfo>) {
    match client.read() {
        ServerMessage::Snapshot {
            protocol,
            revision,
            entries,
            clients,
            ..
        } => {
            assert_eq!(protocol, PROTOCOL_VERSION);
            (revision, entries, clients)
        }
        other => panic!("expected snapshot, got {other:?}"),
    }
}

#[test]
fn two_devices_share_container_and_receive_incremental_events() {
    let (_server, addr) = start_broker(test_state_path("flow"));
    let mut pc = TestClient::connect(addr);
    pc.send(&hello("default", "pc", "PC", vec![entry("p2", "b"), entry("p1", "a")]));
    let (revision, entries, clients) = take_snapshot(&mut pc);
    assert_eq!(revision, 2);
    assert_eq!(entries.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), vec!["p2", "p1"]);
    assert_eq!(entries[0].origin_id, "pc");
    assert_eq!(clients.len(), 1);
    assert!(matches!(pc.read(), ServerMessage::Presence { clients } if clients.len() == 1));

    let mut phone = TestClient::connect(addr);
    phone.send(&hello("default", "phone", "Phone", vec![entry("m2", "d"), entry("m1", "c")]));
    let (_revision, entries, clients) = take_snapshot(&mut phone);
    assert_eq!(
        entries.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
        vec!["p2", "p1", "m2", "m1"]
    );
    assert_eq!(entries[2].origin_id, "phone");
    assert_eq!(clients.len(), 2);
    assert!(matches!(phone.read(), ServerMessage::Presence { clients } if clients.len() == 2));
    for expected_id in ["m2", "m1"] {
        match pc.read() {
            ServerMessage::Insert { entry, front, .. } => {
                assert_eq!(entry.id, expected_id);
                assert!(!front);
                assert_eq!(entry.origin_id, "phone");
            }
            other => panic!("expected append event, got {other:?}"),
        }
    }
    assert!(matches!(pc.read(), ServerMessage::Presence { clients } if clients.len() == 2));

    pc.send(&ClientMessage::Insert {
        entry: entry("x", "new from pc"),
    });
    for client in [&mut pc, &mut phone] {
        match client.read() {
            ServerMessage::Insert { revision, entry, front } => {
                assert_eq!(revision, 5);
                assert_eq!(entry.id, "x");
                assert!(front);
                assert_eq!(entry.origin_id, "pc");
            }
            other => panic!("expected front insert, got {other:?}"),
        }
    }

    phone.send(&ClientMessage::Delete { id: "p1".into() });
    for client in [&mut pc, &mut phone] {
        match client.read() {
            ServerMessage::Delete { revision, ids } => {
                assert_eq!(revision, 6);
                assert_eq!(ids, vec!["p1".to_string()]);
            }
            other => panic!("expected delete, got {other:?}"),
        }
    }

    drop(phone);
    // Presence after a disconnect is asynchronous; don't make the assertion
    // timing-sensitive.  The container state is what matters.
    drop(pc);
}

#[test]
fn broker_persists_room_container() {
    let data_path = test_state_path("persist");
    let (_first_server, addr) = start_broker(data_path.clone());
    let mut first = TestClient::connect(addr);
    first.send(&hello("persist-room", "first", "PC", vec![entry("p1", "saved")]));
    let _ = take_snapshot(&mut first);
    let _ = first.read();
    first.send(&ClientMessage::Insert {
        entry: entry("p2", "saved newest"),
    });
    match first.read() {
        ServerMessage::Insert { entry, front, .. } => {
            assert_eq!(entry.id, "p2");
            assert!(front);
        }
        other => panic!("expected insert, got {other:?}"),
    }

    // A new broker instance reading the same file (the first server stays alive
    // with an idle room) must restore entries and tombstones.
    let (_second_server, addr2) = start_broker(data_path);
    let mut observer = TestClient::connect(addr2);
    observer.send(&hello("persist-room", "observer", "Phone", vec![]));
    let (revision, entries, clients) = take_snapshot(&mut observer);
    assert_eq!(revision, 2);
    assert_eq!(entries.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), vec!["p2", "p1"]);
    assert_eq!(entries[0].data, "saved newest");
    assert_eq!(clients.len(), 1);
}
