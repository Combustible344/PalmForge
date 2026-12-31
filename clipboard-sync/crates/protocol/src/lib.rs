//! Versioned wire types and framing for the PalmForge clipboard module.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{self, Read, Write};

pub const PROTOCOL_VERSION: u32 = 1;

/// Transport sanity limit only; there are no product-level size limits.
pub const MAX_FRAME_BYTES: usize = 512 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub kind: String,
    pub mime: String,
    #[serde(default = "default_encoding")]
    pub encoding: String,
    pub data: String,
    #[serde(default)]
    pub meta: BTreeMap<String, String>,
    #[serde(default)]
    pub origin_id: String,
    #[serde(default)]
    pub origin_name: String,
    #[serde(default)]
    pub created_at: i64,
}

fn default_encoding() -> String {
    "utf8".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientInfo {
    pub client_id: String,
    pub device_name: String,
    #[serde(default)]
    pub platform: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    Hello {
        protocol: u32,
        room: String,
        client_id: String,
        device_name: String,
        #[serde(default)]
        platform: String,
        #[serde(default)]
        history: Vec<Entry>,
    },
    Insert {
        entry: Entry,
    },
    Delete {
        id: String,
    },
    Clear,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    Snapshot {
        protocol: u32,
        room: String,
        revision: u64,
        entries: Vec<Entry>,
        clients: Vec<ClientInfo>,
    },
    Insert {
        revision: u64,
        entry: Entry,
        front: bool,
    },
    Delete {
        revision: u64,
        ids: Vec<String>,
    },
    Clear {
        revision: u64,
    },
    Presence {
        clients: Vec<ClientInfo>,
    },
    Error {
        message: String,
    },
}

/// Writes one length-prefixed JSON frame.
pub fn write_frame<W: Write, T: Serialize>(writer: &mut W, value: &T) -> io::Result<()> {
    let payload = serde_json::to_vec(value).map_err(io::Error::other)?;
    if payload.len() > MAX_FRAME_BYTES || payload.len() > u32::MAX as usize {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "frame exceeds the transport sanity limit",
        ));
    }
    writer.write_all(&(payload.len() as u32).to_be_bytes())?;
    writer.write_all(&payload)?;
    writer.flush()
}

/// Reads one length-prefixed JSON frame.
pub fn read_frame<R: Read, T: DeserializeOwned>(reader: &mut R) -> io::Result<T> {
    let mut length = [0u8; 4];
    reader.read_exact(&mut length)?;
    let length = u32::from_be_bytes(length) as usize;
    if length == 0 || length > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid frame length",
        ));
    }
    let mut payload = vec![0u8; length];
    reader.read_exact(&mut payload)?;
    serde_json::from_slice(&payload)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_roundtrip_all_message_kinds() {
        let hello = ClientMessage::Hello {
            protocol: PROTOCOL_VERSION,
            room: "default".into(),
            client_id: "pc-1".into(),
            device_name: "PC".into(),
            platform: "windows".into(),
            history: vec![Entry {
                id: "one".into(),
                kind: "text".into(),
                mime: "text/plain".into(),
                encoding: "utf8".into(),
                data: "你好\nPalmForge".into(),
                meta: BTreeMap::new(),
                origin_id: "pc-1".into(),
                origin_name: "PC".into(),
                created_at: 123,
            }],
        };
        let mut bytes = Vec::new();
        write_frame(&mut bytes, &hello).unwrap();
        let decoded: ClientMessage = read_frame(&mut bytes.as_slice()).unwrap();
        match decoded {
            ClientMessage::Hello { history, .. } => {
                assert_eq!(history[0].data, "你好\nPalmForge");
            }
            other => panic!("unexpected message: {other:?}"),
        }

        for message in [
            ServerMessage::Snapshot {
                protocol: PROTOCOL_VERSION,
                room: "default".into(),
                revision: 7,
                entries: vec![],
                clients: vec![ClientInfo {
                    client_id: "pc-1".into(),
                    device_name: "PC".into(),
                    platform: "windows".into(),
                }],
            },
            ServerMessage::Insert {
                revision: 8,
                entry: hello_history_entry(),
                front: true,
            },
            ServerMessage::Delete {
                revision: 9,
                ids: vec!["one".into()],
            },
            ServerMessage::Clear { revision: 10 },
            ServerMessage::Presence { clients: vec![] },
            ServerMessage::Error {
                message: "no".into(),
            },
        ] {
            let mut bytes = Vec::new();
            write_frame(&mut bytes, &message).unwrap();
            let decoded: ServerMessage = read_frame(&mut bytes.as_slice()).unwrap();
            assert_eq!(
                serde_json::to_value(&message).unwrap(),
                serde_json::to_value(&decoded).unwrap()
            );
        }
    }

    fn hello_history_entry() -> Entry {
        Entry {
            id: "one".into(),
            kind: "text".into(),
            mime: "text/plain".into(),
            encoding: "utf8".into(),
            data: "hello".into(),
            meta: BTreeMap::new(),
            origin_id: "pc-1".into(),
            origin_name: "PC".into(),
            created_at: 1,
        }
    }

    #[test]
    fn invalid_frames_are_rejected() {
        let len = Vec::from(0u32.to_be_bytes());
        assert!(read_frame::<_, ClientMessage>(&mut len.as_slice()).is_err());
        let too_large = Vec::from(((MAX_FRAME_BYTES + 1) as u32).to_be_bytes());
        assert!(read_frame::<_, ClientMessage>(&mut too_large.as_slice()).is_err());

        let mut bad = Vec::new();
        bad.extend_from_slice(&2u32.to_be_bytes());
        bad.extend_from_slice(b"{}");
        let result: io::Result<ClientMessage> = read_frame(&mut bad.as_slice());
        assert!(result.is_err());
    }
}
