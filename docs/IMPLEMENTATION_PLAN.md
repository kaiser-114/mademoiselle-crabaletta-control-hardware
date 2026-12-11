# Furina Control Center — Implementation Plan

> Status: Phase 0 Audit Complete (Proceeding to Phase 1 & Phase 2)  
> Target Hardware Baseline (Observed Read-Only): `ASUSTeK COMPUTER INC.` / `ASUS Vivobook 16 V3607VU_V3607VU` / BIOS `V3607VU.305` / `Intel(R) Core(TM) 5 210H` / `NVIDIA GeForce RTX 4050 Laptop GPU` + `Intel(R) Graphics` / 16 GB RAM / Windows 11 (Build 26300)

---

## 1. Environment Audit Summary

| Component | Verified Value | Status |
|---|---|---|
| OS | Windows 11 Home Single Language (10.0.26300, 64-bit) | Ready |
| Rust & Cargo | `rustc 1.100.0`, `cargo 1.100.0` (`stable-x86_64-pc-windows-msvc`) | Ready |
| Rust Linting/Formatting | `clippy 0.1.100`, `rustfmt 1.11.0-stable` | Ready |
| Node.js & npm | `Node v24.20.0`, `npm 11.19.0` | Ready |
| Build Tools & WebView2 | VS 2022 + Windows SDK `10.0.26100.0` + WebView2 `158.0.4370.61` | Ready |
| Tauri CLI | Not globally installed — install `@tauri-apps/cli` (`^2`) locally in devDependencies | Action in Phase 1 |
| Repository State | New project initialized in `furina-control-center/` | Ready |

No critical blockers found.

---

## 2. Planned Dependencies & Rationale

### Rust (`src-tauri/Cargo.toml`)
| Crate | License | Rationale |
|---|---|---|
| `tauri` (`v2`, feature `tray-icon`) | Apache-2.0 / MIT | Desktop shell, multi-window orchestration, native `TrayIconBuilder` |
| `tauri-build` (`v2`) | Apache-2.0 / MIT | Tauri build script & capability compilation |
| `tauri-plugin-single-instance` (`v2`) | Apache-2.0 / MIT | Enforce single running instance and focus existing window on relaunch |
| `serde`, `serde_json` | Apache-2.0 / MIT | Typed IPC payloads and JSON policy serialization |
| `tokio` | MIT | Async background telemetry scheduler & hardware timeout guards |
| `rusqlite` (`bundled`) | MIT | Offline SQLite persistence with versioned migrations; keeps all SQL and validation in Rust |
| `thiserror` | Apache-2.0 / MIT | Explicit typed errors for domain, storage, and hardware providers |
| `tracing`, `tracing-subscriber`, `tracing-appender` | MIT | Structured diagnostics with rolling local logs (redacting sensitive IDs) |
| `chrono` | Apache-2.0 / MIT | Timestamps for profiles, capability snapshots, and action history |
| `uuid` | Apache-2.0 / MIT | Stable IDs for user-created profiles |

### Frontend (`package.json`)
| Package | License | Rationale |
|---|---|---|
| `react`, `react-dom` | MIT | Component UI for Main Dashboard and Quick Control Panel |
| `@tauri-apps/api` (`^2`) | Apache-2.0 / MIT | Typed `invoke` and event listener bindings |
| `@tauri-apps/cli` (`^2`, dev) | Apache-2.0 / MIT | Local Tauri v2 CLI for `dev` and `build` |
| `vite`, `@vitejs/plugin-react`, `typescript` | MIT / Apache-2.0 | Fast frontend bundler and strict type checking |
| `tailwindcss`, `@tailwindcss/vite` | MIT | Token-based dark gaming utility theme (`Furina` identity) |
| `lucide-react` | ISC | Clean technical icons (no proprietary ASUS/Armoury Crate icons) |
| `vitest`, `@testing-library/react`, `@testing-library/jest-dom`, `jsdom` | MIT | Frontend unit & component tests |

---

## 3. Architecture & Safety Decisions

1. **Single Source of Truth in Rust (`AppState`)**:
   - Main Dashboard and Quick Control Panel read from and mutate a single Rust-managed `AppState` (protected by `tokio::sync::RwLock` / `Mutex` where appropriate).
   - Every UI write passes Rust-side validation (range clamping, capability checks, non-empty names, built-in protection) before reaching any provider.
2. **Modular Provider Abstraction (`providers/`)**:
   - Separate traits: `CapabilityProvider`, `TelemetryProvider`, `ProfileControlProvider`, `DisplayProvider`, `BatteryProvider`, `CoolingProvider`.
   - Phase 1 & 2 run exclusively on `MockHardwareProvider`, clearly labeled `DEMO` in the UI, with unverified hardware controls disabled/marked `UNKNOWN` or `MOCK`.
3. **Least-Privilege Security**:
   - No `tauri-plugin-sql` or raw SQL from WebView; SQLite lives inside Rust `storage/`.
   - No arbitrary shell execution IPC commands.
   - No raw EC register writes, MSRs, or firmware modifications.
   - Window close hides the main window to system tray; only explicit `Exit Furina` stops background tasks and exits.

---

## 4. Phased Roadmap & Acceptance Criteria

### Phase 0 — Audit & Design Baseline (Complete)
- [x] Verify Rust, Cargo, Node.js, npm, VS2022/SDK, WebView2.
- [x] Read-only SMBIOS/WMI baseline capture (`V3607VU_V3607VU`, BIOS `V3607VU.305`).
- [x] Create `docs/IMPLEMENTATION_PLAN.md`, `docs/HARDWARE_CAPABILITY_MATRIX.md`, `docs/TEST_PLAN.md`, `docs/ADR/0001-architecture-baseline.md`.

### Phase 1 — Foundation & UI Shell
**Scope:**
- Scaffold Tauri 2 + Rust + React + TypeScript + Tailwind project.
- Implement Rust domain model (`profile`, `telemetry`, `device`, `capability`, `settings`, `error`) + `MockHardwareProvider`.
- Implement SQLite persistence (`migrations`, `profiles`, `profile_policies`, `app_settings`, `hardware_capabilities`, `action_history`) with built-in immutable templates (`Power Saver`, `Balanced`, `Performance`, `Custom`).
- Implement Armoury Crate-inspired Furina dark UI: permanent sidebar, header (device/mode/service badge + `DEMO` badge), Overview dashboard with live mock telemetry & sparkline graphs, Performance, Cooling, Display, Battery, Profiles (CRUD + AC/Battery policy editing), Device Info, Settings.

**Acceptance Criteria:**
- `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test` all pass.
- `npm run build` and `npm test` pass.
- `npx tauri build` succeeds cleanly.
- Profiles persist across restarts in SQLite; built-in profiles cannot be deleted; AC and Battery policies store separately; invalid numeric values are rejected/clamped in Rust.

### Phase 2 — System Tray & Quick Control Panel
**Scope:**
- `TrayIconBuilder` with Furina icon and native context menu (`Open Dashboard`, quick profile items, `Exit Furina`).
- Frameless compact `quick-panel` Tauri window toggled by tray left-click, positioned near taskbar/tray with focus-loss auto-hide.
- Quick Control Panel synced with Rust `AppState`: displays active profile, AC/battery status, `DEMO` telemetry, brightness slider (mock-backed), quick profile buttons (`Power Saver`, `Balanced`, `Performance`, `Custom`, favorites), pending/success/error feedback, Open Dashboard, and Exit.
- `tauri-plugin-single-instance` focusing main window on second launch.
- Hide-on-close (`CloseRequested` prevents exit and hides main window when `minimize_to_tray` is enabled); `Exit Furina` stops scheduler cleanly and exits.

**Acceptance Criteria:**
- Tray icon stays active when main window is hidden.
- Left-click opens/toggles Quick Control Panel without spawning duplicate windows.
- Right-click opens native tray menu; `Exit Furina` terminates the process cleanly.
- Second launch focuses existing instance instead of starting a duplicate process.
- Switching profile in Quick Control updates Main Dashboard state immediately (single source of truth).

### Phase 3 — Read-Only Hardware Monitoring (Future)
- Real Windows SMBIOS/WMI, battery, DisplayConfig/EDID, and NVML read-only telemetry with `UNKNOWN`/`UNSUPPORTED` capability discovery.

### Phase 4 — Safe Control Integration (Future)
- Internal WMI brightness, external DDC/CI brightness, documented Windows power plans, and SKU-verified ASUS WMI controls only.

### Phase 5 — Advanced Power/Thermal & Release Readiness (Future)
- Power Budget Manager, soft thermal target policy, AC/DC automation, installer, full security & license audit.

---

## 5. Risks & Mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| ASUS V16 `V3607VU` exposes limited or undocumented ASUS WMI fan/charge controls | High | Keep all ASUS-specific writes `UNKNOWN` until read-only & probe verification in Phase 3/4; never write raw EC registers. |
| DDC/CI unsupported over specific HDMI/USB-C/dock cables | Medium | Treat display enumeration and DDC/CI brightness write as separate capabilities per display path. |
| Windows notification area places icon in Hidden Icons overflow | Low (UX) | Document clearly that Windows controls overflow visibility; never claim software can force pinned placement. |
| Tray Quick Panel positioning across multi-monitor & DPI scales | Medium | Clamp Quick Panel coordinates to active monitor work area using Tauri monitor/cursor bounds. |
