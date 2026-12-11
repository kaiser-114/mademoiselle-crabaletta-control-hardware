# Mademoiselle Crabaletta

Native Windows desktop hardware monitoring, power profile management, and multi-display brightness control utility built in **pure Rust + Slint 1.19 + SQLite** (zero WebView2 / Chromium / Node.js runtime).

---

## Requirements

- **OS:** Windows 10 / Windows 11 (64-bit)
- **Build tools (from source):**
  - [Rust toolchain](https://rustup.rs/) (`stable-x86_64-pc-windows-msvc`)
  - Visual Studio Build Tools (MSVC C++ linker & Windows SDK)
- **Optional hardware drivers:**
  - **NVIDIA Driver** (`nvml.dll`) — for live GPU temperature, clock, load, and power draw.
  - **[PawnIO](https://pawnio.eu/) (`namazso.PawnIO`)** — official signed driver for direct Intel package temperature (`0x1B1`) and PL1/PL2 (`MSR_PKG_POWER_LIMIT`) tuning (requires running elevated via the in-app **Admin / Elevate** button).

---

## Installation

### Option A: Download Prebuilt Binary (Fastest)

1. Download `mademoiselle-crabaletta.exe` from the [Latest GitHub Release](https://github.com/kaiser-114/mademoiselle-crabaletta-control-hardware/releases/latest).
2. Move it to a permanent folder (e.g., `%LOCALAPPDATA%\Programs\MademoiselleCrabaletta\`) and double-click to run.

### Option B: Build from Source

#### 1. Install Optional Signed MSR Driver (Recommended for Intel PL1/PL2)

```powershell
winget install --id namazso.PawnIO --exact --accept-package-agreements --accept-source-agreements
```

#### 2. Clone & Build from Source

```powershell
git clone https://github.com/kaiser-114/mademoiselle-crabaletta-control-hardware.git
cd mademoiselle-crabaletta-control-hardware

cargo build --release --bin mademoiselle-crabaletta
```

The standalone executable is created at:

```text
target\release\mademoiselle-crabaletta.exe
```

#### 3. Place & Run on Windows

Copy `mademoiselle-crabaletta.exe` to a permanent folder (for example `%LOCALAPPDATA%\Programs\MademoiselleCrabaletta\`) and run it:

```powershell
New-Item -ItemType Directory -Force "$env:LOCALAPPDATA\Programs\MademoiselleCrabaletta" | Out-Null
Copy-Item "target\release\mademoiselle-crabaletta.exe" "$env:LOCALAPPDATA\Programs\MademoiselleCrabaletta\mademoiselle-crabaletta.exe" -Force
Start-Process "$env:LOCALAPPDATA\Programs\MademoiselleCrabaletta\mademoiselle-crabaletta.exe"
```

- **Auto-start on Windows sign-in:** Open the **Settings** tab inside the tray panel and toggle **Start with Windows** (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run\MademoiselleCrabaletta --minimized`), then click **Save**.
- **Elevate for PawnIO MSR tuning:** Click **Admin** (Power tab footer) or **Elevate** (Settings tab) to relaunch with a standard Windows UAC prompt.
- **Pin Tray Icon (Windows 11):** *Windows Settings → Personalization → Taskbar → Other system tray icons* → enable **Mademoiselle Crabaletta**.

---

## Usage & Controls

- **Left-click tray icon:** Toggle the `328 × 276` popup panel near the bottom-right taskbar.
- **Right-click tray icon:** Switch profiles (`Power Saver`, `Balanced`, `Performance`, `Custom`), `Open`, or `Exit`.
- **Switch tabs (`Power` · `Display` · `Profiles` · `Settings`):** Click a tab, scroll the mouse wheel over the tab bar, swipe horizontally (`delta-x`), or press `Left` / `Right` arrow keys. Press `Esc` or `×` to hide back to the system tray.
- **Display Brightness:** Adjusts both internal laptop panels (`WmiMonitorBrightnessMethods`) and external monitors (`DDC/CI` via `dxva2.dll`) using registered EDID monitor names.
- **CLI Flags:**
  - `--minimized` / `--tray-only`: Start silently in the Windows notification area (~2 MB RAM).
  - `--mock`: Run with `MockHardwareProvider` for hardware-independent UI testing.

---

## Workspace Layout

- `crates/furina-core/` — Domain models, validation, capability registry, SQLite persistence (`rusqlite`), Profile Engine, and Windows/NVML/WMI/PDH/PawnIO hardware providers.
- `apps/furina-desktop/` — Native Slint UI (`QuickPanelWindow`, `FurinaTray`), coalesced 60fps brightness worker, on-demand telemetry scheduler, and single-instance launcher (`mademoiselle-crabaletta.exe`).

---

## Development Verification

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
```
