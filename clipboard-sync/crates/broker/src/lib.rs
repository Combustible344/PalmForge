//! Self-hosted clipboard broker: a persistent, ordered clipboard container per
//! room.  See the module README for the privacy model (self-hosted/trusted use).

use palmforge_clipboard_protocol::{
    read_frame, write_frame, ClientInfo, ClientMessage, Entry, ServerMessage, PROTOCOL_VERSION,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io;
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Default, Serialize, Deserialize)]
struct PersistedState {
    #[serde(default)]
    rooms: BTreeMap<String, RoomState>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
struct RoomState {
    #[serde(default)]
    entries: Vec<Entry>,
    #[serde(default)]
    tombstones: BTreeSet<String>,
    #[serde(default)]
    seen_clients: BTreeSet<String>,
    #[serde(default)]
    revision: u64,
}

#[derive(Clone)]
struct ClientHandle {
    room: String,
    client_id: String,
    device_name: String,
    platform: String,
    writer: Arc<Mutex<TcpStream>>,
}

struct Inner {
    rooms: BTreeMap<String, RoomState>,
    clients: HashMap<u64, ClientHandle>,
}

struct Shared {
    data_path: PathBuf,
    inner: Mutex<Inner>,
    next_conn_id: AtomicU64,
}

/// A running broker.  Dropping it does not stop the detached accept thread;
/// the CLI keeps the process alive until it is terminated.
pub struct BrokerServer {
    _shared: Arc<Shared>,
    addr: std::net::SocketAddr,
}

struct RoomSession {
    room: String,
    client_id: String,
    device_name: String,
    platform: String,
}

impl BrokerServer {
    /// Loads persisted rooms and starts accepting clients on `listener`.
    pub fn start(listener: TcpListener, data_path: PathBuf) -> io::Result<Self> {
        let persisted = load_state(&data_path)?;
        let addr = listener.local_addr()?;
        let shared = Arc::new(Shared {
            data_path,
            inner: Mutex::new(Inner {
                rooms: persisted.rooms,
                clients: HashMap::new(),
            }),
            next_conn_id: AtomicU64::new(1),
        });
        let accept_shared = Arc::clone(&shared);
        thread::Builder::new()
            .name("palmforge-clipboard-accept".into())
            .spawn(move || accept_loop(listener, accept_shared))
            .map_err(io::Error::other)?;
        Ok(Self {
            _shared: shared,
            addr,
        })
    }

    pub fn local_addr(&self) -> std::net::SocketAddr {
        self.addr
    }

}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

fn load_state(path: &Path) -> io::Result<PersistedState> {
    match fs::read(path) {
        Ok(bytes) => {
            if bytes.iter().all(|byte| byte.is_ascii_whitespace()) {
                return Ok(PersistedState::default());
            }
            serde_json::from_slice(&bytes).map_err(|error| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("cannot parse broker state {}: {error}", path.display()),
                )
            })
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(PersistedState::default()),
        Err(error) => Err(error),
    }
}

fn save_state(path: &Path, rooms: &BTreeMap<String, RoomState>) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let persisted = PersistedState {
        rooms: rooms.clone(),
    };
    let bytes = serde_json::to_vec(&persisted).map_err(io::Error::other)?;
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, bytes)?;
    if path.exists() {
        // Windows' rename cannot replace an existing file on every filesystem;
        // a short-lived backup keeps the operation safe enough for self-hosting.
        let backup = path.with_extension("json.bak");
        let _ = fs::remove_file(&backup);
        let _ = fs::rename(path, &backup);
        match fs::rename(&temp, path) {
            Ok(()) => {
                let _ = fs::remove_file(&backup);
            }
            Err(error) => {
                let _ = fs::rename(&backup, path);
                return Err(error);
            }
        }
    } else {
        fs::rename(&temp, path)?;
    }
    Ok(())
}

fn persist(shared: &Shared, inner: &Inner) {
    if let Err(error) = save_state(&shared.data_path, &inner.rooms) {
        eprintln!(
            "[broker] warning: cannot save state {}: {error}",
            shared.data_path.display()
        );
    }
}

fn send_to_writer(
    writer: &Arc<Mutex<TcpStream>>,
    message: &ServerMessage,
    conn_label: &str,
) {
    let result = match writer.lock() {
        Ok(mut stream) => write_frame(&mut *stream, message),
        Err(_) => return,
    };
    if let Err(error) = result {
        eprintln!("[broker] send to {conn_label} failed: {error}");
        if let Ok(stream) = writer.lock() {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

fn send_to_room(inner: &Inner, room: &str, message: &ServerMessage, except_conn: Option<u64>) {
    for (id, handle) in &inner.clients {
        if handle.room != room || Some(*id) == except_conn {
            continue;
        }
        send_to_writer(&handle.writer, message, &handle.device_name);
    }
}

fn clients_for_room(inner: &Inner, room: &str) -> Vec<ClientInfo> {
    let mut clients: Vec<ClientInfo> = inner
        .clients
        .values()
        .filter(|handle| handle.room == room)
        .map(|handle| ClientInfo {
            client_id: handle.client_id.clone(),
            device_name: handle.device_name.clone(),
            platform: handle.platform.clone(),
        })
        .collect();
    clients.sort_by(|left, right| {
        left.device_name
            .cmp(&right.device_name)
            .then_with(|| left.client_id.cmp(&right.client_id))
    });
    clients
}

fn stamp_entry(entry: &mut Entry, session: &RoomSession) {
    entry.origin_id = session.client_id.clone();
    entry.origin_name = session.device_name.clone();
    if !session.platform.is_empty() {
        entry
            .meta
            .insert("platform".to_string(), session.platform.clone());
    }
    if entry.encoding.is_empty() {
        entry.encoding = "utf8".to_string();
    }
    if entry.created_at <= 0 {
        entry.created_at = now_millis();
    }
}

fn valid_entry(entry: &Entry) -> bool {
    !entry.id.trim().is_empty() && !entry.kind.trim().is_empty() && !entry.mime.trim().is_empty()
}

/// Merges a client's local history into the room.
///
/// Unknown entries from a device joining for the first time are appended, in
/// join order.  Unknown entries from a previously seen device are offline
/// copies, so they are prepended.  Existing entries and tombstoned entries are
/// never resurrected.
///
/// Returns events that existing online clients need to apply; the joining
/// client gets a snapshot instead.
fn merge_history(
    room: &mut RoomState,
    known_client: bool,
    session: &RoomSession,
    history: Vec<Entry>,
) -> Vec<ServerMessage> {
    let mut known_ids: HashSet<String> = room
        .entries
        .iter()
        .map(|entry| entry.id.clone())
        .chain(room.tombstones.iter().cloned())
        .collect();
    let mut unknown = Vec::new();
    for mut entry in history {
        if !valid_entry(&entry) {
            continue;
        }
        if !known_ids.insert(entry.id.clone()) {
            continue;
        }
        stamp_entry(&mut entry, session);
        unknown.push(entry);
    }

    let mut events = Vec::new();
    if known_client {
        if unknown.is_empty() {
            return events;
        }
        let mut new_entries = unknown.clone();
        new_entries.extend(room.entries.drain(..));
        for entry in unknown.iter().rev() {
            room.revision += 1;
            events.push(ServerMessage::Insert {
                revision: room.revision,
                entry: entry.clone(),
                front: true,
            });
        }
        room.entries = new_entries;
    } else {
        for entry in unknown {
            room.revision += 1;
            room.entries.push(entry.clone());
            events.push(ServerMessage::Insert {
                revision: room.revision,
                entry,
                front: false,
            });
        }
    }
    events
}

fn accept_loop(listener: TcpListener, shared: Arc<Shared>) {
    loop {
        match listener.accept() {
            Ok((stream, peer)) => {
                let connection_shared = Arc::clone(&shared);
                let conn_id = shared.next_conn_id.fetch_add(1, Ordering::Relaxed);
                if let Err(error) = thread::Builder::new()
                    .name(format!("palmforge-clipboard-client-{conn_id}"))
                    .spawn(move || {
                        if let Err(error) =
                            handle_connection(stream, connection_shared, conn_id, peer)
                        {
                            eprintln!("[broker] connection from {peer} ended: {error}");
                        }
                    })
                {
                    eprintln!("[broker] cannot spawn client thread: {error}");
                }
            }
            Err(error) => {
                eprintln!("[broker] accept error: {error}");
                thread::sleep(Duration::from_millis(200));
            }
        }
    }
}

fn handle_connection(
    stream: TcpStream,
    shared: Arc<Shared>,
    conn_id: u64,
    peer: std::net::SocketAddr,
) -> io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
    let writer = Arc::new(Mutex::new(stream.try_clone()?));
    let mut reader = stream;

    let hello: ClientMessage = match read_frame(&mut reader) {
        Ok(message) => message,
        Err(error) => {
            eprintln!("[broker] bad handshake from {peer}: {error}");
            return Ok(());
        }
    };
    let ClientMessage::Hello {
        protocol,
        room,
        client_id,
        device_name,
        platform,
        history,
    } = hello
    else {
        send_to_writer(
            &writer,
            &ServerMessage::Error {
                message: "first frame must be hello".into(),
            },
            "unknown",
        );
        return Ok(());
    };
    if protocol != PROTOCOL_VERSION {
        send_to_writer(
            &writer,
            &ServerMessage::Error {
                message: format!("unsupported protocol version {protocol}"),
            },
            "unknown",
        );
        return Ok(());
    }
    if room.trim().is_empty() || client_id.trim().is_empty() {
        send_to_writer(
            &writer,
            &ServerMessage::Error {
                message: "room and client_id must not be empty".into(),
            },
            "unknown",
        );
        return Ok(());
    }
    let device_name = if device_name.trim().is_empty() {
        client_id.clone()
    } else {
        device_name
    };
    let session = RoomSession {
        room: room.clone(),
        client_id: client_id.clone(),
        device_name: device_name.clone(),
        platform: platform.clone(),
    };

    let mut kicked = Vec::new();
    {
        let mut inner = shared
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        let duplicate_conn_ids: Vec<u64> = inner
            .clients
            .iter()
            .filter(|(_, handle)| handle.room == room && handle.client_id == client_id)
            .map(|(id, _)| *id)
            .collect();
        for old_id in duplicate_conn_ids {
            if let Some(old) = inner.clients.remove(&old_id) {
                kicked.push(old.writer);
            }
        }

        let mut state_changed = false;
        let revision;
        let entries;
        let merge_events;
        {
            let room_state = inner.rooms.entry(room.clone()).or_default();
            let known_client = room_state.seen_clients.contains(&client_id);
            if !known_client {
                room_state.seen_clients.insert(client_id.clone());
                state_changed = true;
            }
            merge_events = merge_history(room_state, known_client, &session, history);
            if !merge_events.is_empty() {
                state_changed = true;
            }
            revision = room_state.revision;
            entries = room_state.entries.clone();
        }

        inner.clients.insert(
            conn_id,
            ClientHandle {
                room: room.clone(),
                client_id: client_id.clone(),
                device_name: device_name.clone(),
                platform: platform.clone(),
                writer: Arc::clone(&writer),
            },
        );
        if state_changed {
            persist(&shared, &inner);
        }

        let clients = clients_for_room(&inner, &room);
        let snapshot = ServerMessage::Snapshot {
            protocol: PROTOCOL_VERSION,
            room: room.clone(),
            revision,
            entries: entries.clone(),
            clients: clients.clone(),
        };
        // Holding the state lock while sending the snapshot guarantees that this
        // client receives its snapshot before any later room broadcast.
        send_to_writer(&writer, &snapshot, &device_name);
        // Existing online clients apply the history merged by this join.  The
        // joining client already has those entries in its snapshot.
        let existing_handles: Vec<Arc<Mutex<TcpStream>>> = inner
            .clients
            .iter()
            .filter(|(id, handle)| **id != conn_id && handle.room == room)
            .map(|(_, handle)| Arc::clone(&handle.writer))
            .collect();
        for target in &existing_handles {
            for event in &merge_events {
                send_to_writer(target, event, "room peer");
            }
        }
        let presence = ServerMessage::Presence {
            clients: clients.clone(),
        };
        send_to_room(&inner, &room, &presence, None);
    }
    for old_writer in kicked {
        if let Ok(stream) = old_writer.lock() {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    eprintln!(
        "[broker] {device_name} joined room '{room}' from {peer} (client {client_id})"
    );
    reader.set_read_timeout(None)?;

    let result = session_loop(
        &mut reader,
        &writer,
        &shared,
        conn_id,
        &session,
    );
    cleanup_connection(&shared, conn_id, &session);
    if let Err(error) = result {
        if error.kind() != io::ErrorKind::UnexpectedEof
            && error.kind() != io::ErrorKind::ConnectionReset
        {
            eprintln!("[broker] {device_name} connection error: {error}");
        }
    }
    eprintln!("[broker] {device_name} left room '{room}'");
    Ok(())
}

fn session_loop(
    reader: &mut TcpStream,
    writer: &Arc<Mutex<TcpStream>>,
    shared: &Arc<Shared>,
    conn_id: u64,
    session: &RoomSession,
) -> io::Result<()> {
    loop {
        let message: ClientMessage = read_frame(reader)?;
        match message {
            ClientMessage::Insert { entry } => {
                if let Err(message) = insert_entry(shared, conn_id, session, entry) {
                    send_to_writer(writer, &ServerMessage::Error { message }, &session.device_name);
                }
            }
            ClientMessage::Delete { id } => {
                if let Err(message) = delete_entry(shared, conn_id, session, &id) {
                    send_to_writer(writer, &ServerMessage::Error { message }, &session.device_name);
                }
            }
            ClientMessage::Clear => {
                if let Err(message) = clear_room(shared, conn_id, session) {
                    send_to_writer(writer, &ServerMessage::Error { message }, &session.device_name);
                }
            }
            ClientMessage::Hello { .. } => send_to_writer(
                writer,
                &ServerMessage::Error {
                    message: "hello can only be sent once".into(),
                },
                &session.device_name,
            ),
        }
    }
}

fn insert_entry(
    shared: &Shared,
    conn_id: u64,
    session: &RoomSession,
    mut entry: Entry,
) -> Result<(), String> {
    if !valid_entry(&entry) {
        return Err("entry requires id, kind and mime".into());
    }
    let mut inner = shared
        .inner
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let Some(handle) = inner.clients.get(&conn_id) else {
        return Err("not connected".into());
    };
    if handle.room != session.room || handle.client_id != session.client_id {
        return Err("client identity changed".into());
    }
    let room = inner
        .rooms
        .get_mut(&session.room)
        .ok_or_else(|| "room is missing".to_string())?;
    if room.entries.iter().any(|current| current.id == entry.id)
        || room.tombstones.contains(&entry.id)
    {
        return Err("entry id already exists or was deleted".into());
    }
    stamp_entry(&mut entry, session);
    room.entries.insert(0, entry.clone());
    room.revision += 1;
    let revision = room.revision;
    persist(shared, &inner);
    let message = ServerMessage::Insert {
        revision,
        entry,
        front: true,
    };
    send_to_room(&inner, &session.room, &message, None);
    Ok(())
}

fn delete_entry(
    shared: &Shared,
    conn_id: u64,
    session: &RoomSession,
    id: &str,
) -> Result<(), String> {
    let mut inner = shared
        .inner
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let Some(handle) = inner.clients.get(&conn_id) else {
        return Err("not connected".into());
    };
    if handle.room != session.room || handle.client_id != session.client_id {
        return Err("client identity changed".into());
    }
    let Some(room) = inner.rooms.get_mut(&session.room) else {
        return Err("room is missing".into());
    };
    let Some(position) = room.entries.iter().position(|entry| entry.id == id) else {
        return Err("entry not found".into());
    };
    room.entries.remove(position);
    room.tombstones.insert(id.to_string());
    room.revision += 1;
    let revision = room.revision;
    persist(shared, &inner);
    let message = ServerMessage::Delete {
        revision,
        ids: vec![id.to_string()],
    };
    send_to_room(&inner, &session.room, &message, None);
    Ok(())
}

fn clear_room(
    shared: &Shared,
    conn_id: u64,
    session: &RoomSession,
) -> Result<(), String> {
    let mut inner = shared
        .inner
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let Some(handle) = inner.clients.get(&conn_id) else {
        return Err("not connected".into());
    };
    if handle.room != session.room || handle.client_id != session.client_id {
        return Err("client identity changed".into());
    }
    let Some(room) = inner.rooms.get_mut(&session.room) else {
        return Err("room is missing".into());
    };
    if room.entries.is_empty() {
        return Err("container is already empty".into());
    }
    for entry in room.entries.drain(..) {
        room.tombstones.insert(entry.id);
    }
    room.revision += 1;
    let revision = room.revision;
    persist(shared, &inner);
    let message = ServerMessage::Clear { revision };
    send_to_room(&inner, &session.room, &message, None);
    Ok(())
}

fn cleanup_connection(shared: &Shared, conn_id: u64, session: &RoomSession) {
    let mut inner = shared
        .inner
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if inner.clients.remove(&conn_id).is_none() {
        return;
    }
    let clients = clients_for_room(&inner, &session.room);
    let presence = ServerMessage::Presence { clients };
    send_to_room(&inner, &session.room, &presence, None);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, data: &str) -> Entry {
        Entry {
            id: id.into(),
            kind: "text".into(),
            mime: "text/plain".into(),
            encoding: "utf8".into(),
            data: data.into(),
            meta: BTreeMap::new(),
            origin_id: "spoofed".into(),
            origin_name: "spoofed".into(),
            created_at: 1,
        }
    }

    fn session(client_id: &str, device: &str) -> RoomSession {
        RoomSession {
            room: "default".into(),
            client_id: client_id.into(),
            device_name: device.into(),
            platform: "windows".into(),
        }
    }

    #[test]
    fn new_device_appends_and_known_device_prepends_offline_copies() {
        let mut room = RoomState::default();
        let pc = session("pc", "PC");
        let events = merge_history(&mut room, false, &pc, vec![entry("p2", "b"), entry("p1", "a")]);
        assert_eq!(events.len(), 2);
        assert!(events.iter().all(|event| matches!(
            event,
            ServerMessage::Insert { front: false, .. }
        )));
        assert_eq!(
            room.entries.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
            vec!["p2", "p1"]
        );
        assert_eq!(room.entries[0].origin_id, "pc");
        assert_eq!(room.entries[0].meta.get("platform").map(String::as_str), Some("windows"));

        let phone = session("phone", "Phone");
        let events = merge_history(&mut room, false, &phone, vec![entry("m2", "d"), entry("m1", "c")]);
        assert_eq!(events.len(), 2);
        assert_eq!(
            room.entries.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
            vec!["p2", "p1", "m2", "m1"]
        );
        assert!(events.iter().all(|event| matches!(
            event,
            ServerMessage::Insert { front: false, .. }
        )));
        assert_eq!(room.revision, 4);

        // The phone reconnects with an offline copy; it is prepended, and the
        // old entries in its history are not duplicated.
        let events = merge_history(
            &mut room,
            true,
            &phone,
            vec![entry("m3", "e"), entry("p2", "b"), entry("p1", "a")],
        );
        assert_eq!(events.len(), 1);
        assert!(matches!(
            &events[0],
            ServerMessage::Insert { front: true, .. }
        ));
        assert_eq!(room.revision, 5);
        assert_eq!(
            room.entries.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
            vec!["m3", "p2", "p1", "m2", "m1"]
        );

        // A live copy is pushed to the head by the mutation helper only; the
        // merge path never treats normal entries as new copies.
        let position = room
            .entries
            .iter()
            .position(|entry| entry.id == "p1")
            .expect("p1 exists");
        room.entries.remove(position);
        room.tombstones.insert("p1".into());
        let events = merge_history(&mut room, true, &pc, vec![entry("p1", "a"), entry("p0", "z")]);
        assert_eq!(events.len(), 1);
        assert_eq!(room.entries[0].id, "p0");
        assert!(room.tombstones.contains("p1"));
        assert_eq!(room.entries.iter().filter(|e| e.id == "p1").count(), 0);
    }

    #[test]
    fn history_deduplicates_ids_within_one_hello() {
        let mut room = RoomState::default();
        let events = merge_history(
            &mut room,
            false,
            &session("pc", "PC"),
            vec![entry("a", "1"), entry("a", "2"), entry("b", "3")],
        );
        assert_eq!(events.len(), 2);
        assert_eq!(room.entries.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), vec!["a", "b"]);
    }
}
