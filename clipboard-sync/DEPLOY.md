# Deploying the clipboard broker

The broker is a single small Rust service.  It stores one ordered clipboard
container per room and pushes versioned events over plain TCP.  It is intended
for a trusted self-hosted server; version 1 deliberately has no authentication,
TLS or rate limits.

## Docker (recommended)

On the cloud server (Linux, Docker + Compose installed):

```bash
cd clipboard-sync
docker compose up -d --build
```

Then allow inbound **TCP 47810** in the cloud firewall / security group.  Check
the service:

```bash
docker compose logs -f clipboard-broker
```

The container stores its room container, tombstones and seen-device IDs in the
bind-mounted `./data/broker.json`.  Back up that file if you care about the
shared history; deleting it starts with empty rooms.

Do not publish port `47810` to the whole internet.  If the server has a public
IP, restrict the firewall to your PC/phone egress addresses, use a VPN, or put
it behind a private overlay network.  Adding TLS and authentication later
requires changing the protocol and both clients; this prototype intentionally
leaves that out at the owner's request.

## systemd without Docker

Build on the server (Rust 1.85+):

```bash
cd clipboard-sync
cargo build --release -p palmforge-clipboard-broker
sudo install -Dm755 target/release/palmforge-clipboard-broker \
  /opt/palmforge-clipboard/palmforge-clipboard-broker
sudo install -Dm644 deploy/palmforge-clipboard-broker.service \
  /etc/systemd/system/palmforge-clipboard-broker.service
sudo systemctl daemon-reload
sudo systemctl enable --now palmforge-clipboard-broker
```

The unit stores `broker.json` in `/var/lib/palmforge-clipboard/`.  Adjust the
unit's `ExecStart` and open TCP 47810 in the firewall if needed.

## Client settings

Use the same service address and room on every device:

```text
service: your-server.example:47810
room:    default
```

- **Windows PC**: PalmForge main window → **共享剪贴板设置与容器…** → enable
  **随主机启动剪贴板模块**, fill the broker address, room and device name →
  **保存并应用**.  The module can also be run standalone with
  `palmforge-clipboard-agent.exe --service host:port --room default --name PC`.
- **Android**: Fcitx clipboard settings → enable PalmForge clipboard sync →
  fill the broker address and room; leave device name blank to use the phone
  model.  Open **共享剪贴板容器** from the same settings page to view/copy/delete
  entries.  The payload bridge runs inside the default input method because
  Android only lets the active IME access the clipboard in the background.

The first client to join a room seeds it with its local history; later clients
append behind in join order.  Subsequent live copies are pushed to the front.
Deleting or clearing is broadcast by ID and leaves tombstones so offline
devices cannot resurrect deleted items.  With only one client online the broker
still keeps the room container so a second device can join later and catch up.

## Module-only builds

```powershell
# from D:\workspace\PalmForge
cargo build --release --manifest-path clipboard-sync\Cargo.toml
```

This produces:

```text
clipboard-sync/target/release/palmforge-clipboard-broker.exe
clipboard-sync/target/release/palmforge-clipboard-agent.exe
```

The PalmForge host release binary embeds the Windows agent library (path
dependency on `clipboard-sync/crates/windows-agent`) and only starts it when
the clipboard setting is enabled.  The broker is never embedded in PalmForge
and can be updated or deployed independently.

