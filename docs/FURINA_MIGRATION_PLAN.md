# Furina Control Center — Native Rust + Slint Migration Plan

> Scope: Migrate presentation layer & desktop shell from Tauri 2 + React + TypeScript + WebView2 to pure Rust + Slint 1.19 (`SystemTrayIcon`), while preserving all verified domain, SQLite, and hardware provider modules.

---

## 1. Current Architecture Inspection (`src-tauri/`)

| Module | Coupling to Tauri | Migration Disposition |
|---|---|---|
| `src/domain/*` (`capability`, `device`, `profile`, `settings`, `telemetry`) | None | **Reuse 100% unchanged** |
| `src/error.rs` | `IpcErrorPayload` serde helper (minor) | **Reuse**, keep typed `FurinaError` |
| `src/storage/mod.rs` (`rusqlite`) | None | **Reuse 100% unchanged** |
| `src/providers/*` (`traits`, `mock`, `real`, `nvidia`, `windows/*`) | None | **Reuse 100% unchanged** (fix `FreeLibrary` & WMI session reuse in Phase C) |
| `src/core/validation.rs`, `capability_registry.rs`, `profile_engine.rs` | None | **Reuse 100% unchanged** |
| `src/core/state.rs` | Constants for Tauri events (`EVENT_*`) | **Adapt**: replace Tauri `AppHandle::emit` with typed Rust callback / Slint `invoke_from_event_loop` |
| `src/core/scheduler.rs` | Uses `tauri::async_runtime` + `AppHandle::emit` | **Adapt**: run only when Dashboard or Quick Panel is visible (`std::thread` / Tokio timer paused in tray-only mode) |
| `src/commands/mod.rs` | `#[tauri::command]` IPC layer | **Delete in Phase F**, replaced by direct Rust method calls on `AppState` |
| `src/tray/mod.rs` | `tauri::tray::TrayIconBuilder` + `WebviewWindow` | **Replace** with Slint `SystemTrayIcon` + native Slint `Window`s |
| `src/` (React + TS + Vite + Tailwind + `node_modules`) | Entire frontend stack | **Delete in Phase F** after Phases A–E pass |

---

## 2. Migration Phases & Acceptance Gates

### Phase A — Slint Proof of Concept (Current Phase)
- Create standalone `furina-slint-poc/` crate (leaving `src-tauri/` completely intact).
- Implement `SystemTrayIcon` (tray-only startup, left-click Quick Panel, right-click menu with profile switching + Open Dashboard + Exit).
- Implement `QuickPanelWindow` (frameless compact popover) and `DashboardWindow` (hide-on-close).
- **Gate:** `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`, `cargo build --release` pass; tray, Quick Panel, and Dashboard work cleanly.

### Phase B — Head-to-Head Resource Benchmark (Current Phase)
- Measure Tauri (`furina-control-center.exe` + all `msedgewebview2.exe` child processes) vs Slint (`furina-slint-poc.exe`) on the same Windows 11 machine.
- Metrics: Tray-only RAM, Quick Panel RAM, Dashboard RAM (`WorkingSet64` and `PrivateMemorySize64`), Idle CPU %, Active Telemetry CPU %, Startup Time, Profile Switch Latency.
- Record measured results in `docs/FURINA_RESOURCE_BENCHMARK.md`.

### Phase C — Extract `furina-core` & Migrate Business Logic (Next)
- Split `src-tauri/src/{domain,error,storage,providers,core}` into workspace crate `crates/furina-core` with zero Tauri dependency.
- Fix Phase 1 audit items during extraction: `FreeLibrary` in `power.rs`, single shared WMI connection per snapshot, lazy DDC/CI refresh, accurate physical core count (`GetLogicalProcessorInformationEx`).
- **Gate:** All existing 8 Rust unit tests pass in `furina-core`.

### Phase D — Full Furina Slint UI
- Port all 8 views (Overview, Performance, Cooling, Display, Battery, Profiles, Device Info, Settings) and complete Quick Control Panel to `.slint` components using Furina design tokens (`#0B0F16`, `#101722`, `#151E2B`, `#66B8FF`, `#8B83FF`).
- Implement on-demand telemetry polling: stop sensor polling completely in tray-only mode; poll only when Quick Panel or Dashboard is visible.

### Phase E — End-to-End Validation
- Validate SQLite profile persistence, AC/Battery policies, rollback on failure, Windows Power Plan + Overlay switching, internal brightness, NVML GPU telemetry, ASUS fan RPM read-only, HKCU autostart, single-instance, hide-on-close, and clean Exit.

### Phase F — Tauri & Frontend Decommission (Complete)
- Removed `src-tauri/`, `src/`, `package.json`, `vite.config.ts`, `tsconfig.json`, `index.html`, and `node_modules/`.
- Consolidated into root Cargo workspace (`crates/furina-core` + `apps/furina-desktop` producing `target/release/furina-control-center.exe`).
