# DSTForge

[Español](README.md) | **English**

**v2.4.0** — Optimization and diagnostics suite for Windows 10/11, 100% offline.

**What's new in v2.4.0:**
- Zero-dependency frontend JS unit test suite (`node --test` + `node:vm`, 41 tests across 9 suites) integrated as a blocking CI gate.
- Secure UAC elevation (`ShellExecuteExW` / `runas`) in the in-app updater for installations in protected folders (`Program Files`), with *fail-closed* PE + SHA-256 download and verification in `%TEMP%` before elevating and clean cancellation handling (`ERROR_CANCELLED`).
- Preparation for SignPath Foundation code signing (`SECURITY.md`, signing policy in README, and reproducible `.github/workflows/release-build.yml` workflow).

Repository: [https://github.com/megatrondst/DSTForge](https://github.com/megatrondst/DSTForge)

Desktop app written in **Rust** with **Tauri v2**, running a local micro-server
(**axum**, listening on `127.0.0.1:0`, ephemeral port) as the backend for all logic.
The result is a self-contained binary with no external dependencies or internet connection,
featuring native **Acrylic** achieved via direct FFI (`dwmapi`/`user32`), without third-party
libraries like `window-vibrancy`.

## Features

- **Windows 10/11**, self-contained binary and 100% offline.
- **Bilingual ES/EN interface** with live switching, including backend error messages and the system tray menu.
- **Two usage modes**: *Normal* (simplified interface) and *Advanced* (all tools).
- **Read-only scanning**: DSTForge never modifies your files while analyzing.
- **Reversible tweaks**: every applied change can be undone.

## Tabs

| Tab | Contents |
|---|---|
| **Overview** | General system status, scan summary, "Before / After" snapshot, and suggested actions. |
| **Cleanup** | Analysis and cleanup of temporary files, system junk, and opt-in developer/gaming caches. |
| **System** | Detailed hardware info, battery health, services, startup items with offline Authenticode verification, and OS tweaks. |
| **Updates** | Checking and installing Windows and winget updates. |
| **Apps & Games** | Inventory of installed programs and app/game management. |
| **Folders & Files** | Deep folder scanning and disk usage analysis *(Advanced mode)*. |
| **Network** | Network diagnostics and configuration *(Advanced mode)*. |
| **Settings** | Language, UI mode, preferences, and tweak reset. |

## Architecture

Rust backend (`src-tauri/src/`), organized into 20 modules:

| Module | Responsibility |
|---|---|
| `main.rs` | Tauri startup, command registration, and window setup. |
| `server.rs` | Local axum micro-server (`127.0.0.1:0`) and HTTP routes. |
| `api_common.rs` | Shared utilities and types for the internal API. |
| `api_limpieza.rs` | Scanning and temporary file cleanup endpoints. |
| `scan.rs` | Read-only folder and disk scanning engine. |
| `sistema.rs` | System information: OS, hardware, services, startup. |
| `procesos.rs` | Process listing and management. |
| `almacenamiento.rs` | Storage and disk usage analysis. |
| `actualizaciones.rs` | Windows Update and winget integration. |
| `ajustes.rs` | Reversible system tweaks and registry management. |
| `red.rs` | Network diagnostics and configuration. |
| `diagnostico.rs` | Tests and diagnostics (including WinSAT/SMART). |
| `winsat.rs` | Performance benchmarking with `winsat`. |
| `nvme_smart.rs` | SMART data reading for NVMe drives. |
| `reportes.rs` | Report generation and export. |
| `instantaneas.rs` | Overview "Before / After" snapshots and `dstforge_snapshots.json` history. |
| `tareas.rs` | Windows Task Scheduler listing and management. |
| `versiones.rs` | Manual version checks against GitHub Releases. |
| `config.rs` | Persistent application configuration. |
| `ui_prefs.rs` | UI preferences (language, mode, system tray, etc.). |

The twentieth module, `dwm` (direct FFI to `dwmapi.dll`/`user32.dll` for dark mode
and the Acrylic effect), lives inline in `main.rs`, which is why it does not have
its own file.

## Network Activity

DSTForge is **100% offline by default**: nothing connects to the internet on startup
or in the background. The only manual/opt-in actions that access the network are:

| Action | Destination | When |
|---|---|---|
| Check app versions | GitHub Releases (`api.github.com`) | Manual: "Check for updates" button in *Settings*. |
| Search/update apps (winget) | Microsoft (winget/Windows Update) | Manual: "Check for updates" in *Updates*. |
| Download AMDNR Launcher | GitHub (official repo releases) | Manual: download button in *Updates*. |
| Network tests (DNS, stability, tracert) | DNS servers / Internet | Manual: actions in the *Network* tab. |
| Public IP in reports (`api.ipify.org`) | Internet | Only with explicit opt-in `incluir_ip_publica=1` when generating a report; omitted by default (`omitido_offline`). |

## Development

Requirements: [Rust](https://rustup.rs) (stable), [Node.js](https://nodejs.org), and the
[Tauri v2 SDK](https://tauri.app/start/prerequisites/).

```bash
cd src-tauri

# Run in development mode
cargo run

# Run the test suite
cargo test --bin dstforge

# Build the production binary
cargo build --release --bin dstforge

# Build the Windows installer
cargo tauri build
```

## Download Verification (SHA-256)

Verify the integrity of the downloaded installer before running it:

```powershell
Get-FileHash DSTForge_2.4.0_x64-setup.exe -Algorithm SHA256
```

## Privacy

- **No telemetry**: DSTForge sends no data anywhere. Everything runs locally on your machine.
- **Only optional outbound check**: version checking in *Settings* is **manual**
  (never on startup or in the background) and only queries GitHub Releases.
- **Read-only scanning**: analysis never modifies or deletes files.
- **Reversible tweaks**: every applied tweak is logged and can be reverted
  from the *Settings* tab.
- The local micro-server only listens on `127.0.0.1` (loopback), unreachable
  from the network.

## Code signing policy

> *"This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it."*

- **Current status:** DSTForge's application for free open-source code signing with **SignPath Foundation** is currently **pending approval**. Until approval is granted and explicitly announced in a release, Windows binaries are distributed **unsigned** and should be verified using `SHA256SUMS.txt`.
- **Planned attribution upon approval:** *"Free code signing provided by SignPath.io, certificate by SignPath Foundation."*
- See [SECURITY.md](SECURITY.md) for the full vulnerability disclosure policy, team roles, GitHub Actions build provenance, and verification instructions.

## License

Distributed under the [MIT](LICENSE) license. © 2026 megatrondst.

## Trademark Notice

Icons included in `assets/static/icons/` are trademarks of their respective owners.
They are distributed solely to identify applications and games within DSTForge and
do not grant any license to those trademarks.
