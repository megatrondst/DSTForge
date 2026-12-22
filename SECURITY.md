# Security Policy

## Supported Versions

DSTForge is distributed as a Windows 10/11 desktop application under the [MIT License](LICENSE). Security fixes and updates are provided for the current `2.x` release line (latest release published on [GitHub Releases](https://github.com/megatrondst/DSTForge/releases)).

| Version | Supported |
|---|---|
| `2.x` (latest release) | Yes |
| `< 2.0` | No |

## Reporting a Vulnerability

If you discover a security vulnerability, a supply-chain concern, or suspected misuse/abuse of any code signing certificate associated with DSTForge, **do not open a public GitHub issue**.

Please report it privately using GitHub Security Advisories:

- **Private disclosure channel:** [https://github.com/megatrondst/DSTForge/security/advisories/new](https://github.com/megatrondst/DSTForge/security/advisories/new)

Include as much detail as possible (affected version, reproduction steps, impact, and any relevant hashes or logs). We commit to investigating reports promptly, coordinating disclosure responsibly, and cooperating fully with **SignPath Foundation** in any security investigation or certificate revocation procedure if applicable.

---

## Code Signing Policy

### Current Status

DSTForge's application for free open-source code signing through **SignPath Foundation** is currently **pending approval**.

- Until a GitHub Release explicitly states that its binaries are Authenticode-signed, all official Windows binaries are distributed **unsigned** and must be verified using the accompanying `SHA256SUMS.txt` checksum file.
- Upon approval and activation of signing in the release workflow, official releases will include the attribution:
  > *Free code signing provided by [SignPath.io](https://signpath.io), certificate by [SignPath Foundation](https://signpath.org).*

### Team Roles

| Role | GitHub Account(s) |
|---|---|
| **Authors / Committers** | `@megatrondst` |
| **Reviewers** | `@megatrondst` |
| **Approvers** | `@megatrondst` |

Two-factor authentication (**2FA**) is mandatory on both GitHub and SignPath for every team member with repository write access or signing approval permissions.

### Build Provenance & Signing Scope

- **Reproducible CI builds:** All official Windows binaries are compiled directly from version-controlled source code on GitHub Actions using [`.github/workflows/release-build.yml`](.github/workflows/release-build.yml) after passing syntax, unit test, formatting, and Clippy gates (`-D warnings`).
- **Manual signing approval:** Every signing request requires explicit manual review and approval by an authorized **Approver** before any signature is issued.
- **Strict scope:** Only first-party DSTForge Windows binaries built from this repository are eligible for signing:
  - `dstforge.exe` (portable executable)
  - `DSTForge_<version>_x64-setup.exe` (NSIS installer)
- Third-party binaries, external tools, or unverified dependencies are **never** signed under DSTForge's signing policy.

### Privacy Policy

> **This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.**

DSTForge is **100% offline by default** and collects no telemetry, analytics, or crash reports. Its local backend micro-server binds exclusively to `127.0.0.1` (loopback).

The only outbound network actions occur when explicitly initiated by the user:

1. **Manual app update check and download:** Triggered only when the user clicks *"Check for updates"* in *Settings*, querying `api.github.com` / `github.com/megatrondst/DSTForge`. Downloaded updates are verified against `SHA256SUMS.txt` in **fail-closed** mode before any replacement occurs.
2. **Manual package/OS updates (`winget` / Windows Update):** Triggered only when the user explicitly initiates update checks or installations from the *Updates* tab.
3. **Optional manual tools & diagnostics:** Downloading AMDNR Launcher from its official GitHub releases (button in *Updates*), running network diagnostics (DNS/ping/tracert in the *Network* tab), or explicitly opting in (`incluir_ip_publica=1`) to include the public IP in an exported report (omitted by default).

### System Changes & Uninstallation

- **Explicit user consent:** Scanning and diagnostics are strictly read-only. Any cleanup, registry tweak, service adjustment, or system modification requires explicit user action and confirmation, and offers Windows System Restore point creation where applicable.
- **Clean uninstallation:** Installations made with the NSIS installer (`DSTForge_<version>_x64-setup.exe`) register a standard Windows uninstaller accessible from **Windows Settings → Apps → Installed apps** (or Control Panel → Programs and Features). Portable `dstforge.exe` instances can be removed simply by deleting the executable and its user configuration folder.

### Verification

#### 1. Verify SHA-256 checksums (available now)

Download `SHA256SUMS.txt` from the corresponding GitHub Release or workflow artifact and verify the downloaded file in PowerShell:

```powershell
Get-FileHash .\DSTForge_<version>_x64-setup.exe -Algorithm SHA256
Get-FileHash .\dstforge.exe -Algorithm SHA256
```

Compare the output hash (case-insensitive) against the matching entry in `SHA256SUMS.txt`. Do not run the binary if the hash does not match.

#### 2. Verify Authenticode signature (once SignPath signing is enabled)

Once SignPath Foundation approval is granted and a release is published with signed binaries, you can additionally verify the Authenticode signature in PowerShell:

```powershell
Get-AuthenticodeSignature .\DSTForge_<version>_x64-setup.exe | Format-List Status, SignerCertificate, TimeStamperCertificate
```

A valid signed binary will report `Status : Valid` with a certificate issued through SignPath Foundation.
