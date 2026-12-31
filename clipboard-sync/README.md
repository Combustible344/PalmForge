# PalmForge Clipboard Sync

This directory is an independent clipboard-sync module for PalmForge.  It is a
separate Cargo workspace with its own protocol, cloud broker and Windows client.
The PalmForge host only links/starts the Windows client when the user enables
the clipboard module.

The module is designed for **self-hosted, trusted use**.  Version 1 deliberately
has no accounts, tokens, TLS or rate limits.  Do not expose the broker port to
the public internet.

## Roles

```text
Windows clipboard agent ─┐
Android IME agent ───────┼── TCP ──► clipboard broker (cloud / PC)
other agents ────────────┘           room container + persistent state
```

All devices are equal clients.  They join a room and share one ordered
clipboard container.  The broker is authoritative and broadcasts changes as
events; clients never poll the clipboard from the server.

Windows and Android each still have a single-slot system clipboard.  The
shared container is a PalmForge-owned history: on the PC it is shown in the
host's clipboard window, on the phone in the Fcitx **shared clipboard
container** activity.  Clicking a historical entry writes it to that device's
system clipboard without adding or reordering an entry in the container.

The Android agent lives inside the PalmForge Fcitx5 input-method fork because
Android only lets the focused app or the active IME access the clipboard.
Only the transport/client logic is shared conceptually; the Android
implementation is Kotlin and implements the documented wire protocol.

## What is in the room container

Each entry has a stable `id`, `kind`, MIME type, encoding, payload, metadata,
origin and creation time.  Today agents capture text and PNG images; the broker
itself treats payloads as opaque and stores future kinds without changes.
An entry can be any size supported by the transport.

When devices join in order:

1. A device that is new to the room appends its local history to the tail
   (newest first).  The first device seeds the container, the second follows
   behind it.
2. A known device reconnecting prepends entries that the room has not seen,
   because those are copies made while it was offline.
3. A new copy always pushes to the front and is broadcast to the room.
4. Delete/clear operations are broadcast by ID and leave tombstones so a
   reconnecting device cannot resurrect deleted entries.
5. Selecting an old container item only writes it to the local system
   clipboard; it is not a copy and does not create or reorder an entry.

The broker persists the room container, tombstones and seen-device IDs on disk
even when only one client is connected.  That lets a second device join later
and immediately receive the existing container.

The Android bridge is compiled into the PalmForge Fcitx5 fork and enabled
through its clipboard settings.  The host side is an optional module toggled
from PalmForge's own clipboard settings window.

## Quick start

Build everything on this machine:

```powershell
cargo build --release --manifest-path clipboard-sync\Cargo.toml
```

Run a broker (default TCP port `47810`):

```powershell
.\clipboard-sync\target\release\palmforge-clipboard-broker.exe --port 47810 --data .\clipboard-sync\data\broker.json
```

Run the standalone Windows agent (without PalmForge):

```powershell
.\clipboard-sync\target\release\palmforge-clipboard-agent.exe --service 127.0.0.1:47810 --room default --name PC
```

PalmForge embeds the same Windows agent library.  Its GUI has a clipboard
settings/container window, and the host only starts the agent when the module
is enabled.  See [DEPLOY.md](DEPLOY.md) for running the broker on a cloud
server.

## Wire protocol (version 1)

TCP, one connection per client.  Every frame is:

```text
4-byte big-endian payload length, followed by UTF-8 JSON
```

Client -> broker:

```text
{"type":"hello","protocol":1,"room":"default","client_id":"...",
 "device_name":"PC","platform":"windows","history":[Entry...]}
{"type":"insert","entry":Entry}
{"type":"delete","id":"entry-id"}
{"type":"clear"}
```

Broker -> client:

```text
{"type":"snapshot","protocol":1,"room":"default","revision":N,
 "entries":[Entry...],"clients":[ClientInfo...]}
{"type":"insert","revision":N,"entry":Entry,"front":true|false}
{"type":"delete","revision":N,"ids":["..."]}
{"type":"clear","revision":N}
{"type":"presence","clients":[ClientInfo...]}
{"type":"error","message":"..."}
```

`front:true` means a new copy (or a known device's offline copy) and the other
online devices write that entry to their system clipboard.  `front:false` is
history being appended by a newly joining device and is not made current.
When the head entry's origin is not the receiving device, joining clients also
adopt the head on connect, except when their own newer local copy arrived
during the handshake.

The source of truth for all clients is the broker; a connected client never
uploads an entry it merely applied from the broker.
