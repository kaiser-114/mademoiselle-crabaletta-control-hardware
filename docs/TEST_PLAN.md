# Furina Control Center — Test Plan

## 1. Automated Verification Gates (Required Every Phase)

| Check | Command | Purpose |
|---|---|---|
| Rust formatting | `cargo fmt --check` | Enforce consistent Rust code formatting |
| Rust lints | `cargo clippy --all-targets --all-features -- -D warnings` | Zero-warning strict static analysis |
| Rust unit & integration tests | `cargo test` | Domain models, validation, SQLite migrations, profile engine, mock provider, state sync |
| Frontend typecheck & build | `npm run build` | TypeScript compilation + Vite production bundle |
| Frontend unit tests | `npm test` | UI components, `DEMO` badge visibility, capability-disabled controls, IPC client |
| Tauri desktop bundle | `npx tauri build` | Full Windows executable & WebView2 integration build |

## 2. Phase 1 Test Coverage
- SQLite schema migration creation & idempotency on `:memory:` and temp DBs.
- Built-in profiles (`Power Saver`, `Balanced`, `Performance`, `Custom`) seeded automatically and protected from deletion.
- Custom profile CRUD (create, update, duplicate, delete, import/export JSON).
- Separate AC and Battery policy persistence and retrieval.
- Rust-side input validation (clamping/rejecting out-of-range brightness, invalid empty profile names, oversized strings).
- Capability gating: unsupported capabilities return explicit `CapabilityBlocked` error rather than calling provider write methods.
- Profile activation rollback test: when a simulated provider error occurs mid-activation, previous profile remains active and `ApplyReport` surfaces the failure.

## 3. Phase 2 Test Coverage (Tray & Quick Control)
- Single-instance behavior: second process launch signals existing instance and exits without spawning duplicate UI.
- Window close behavior: closing Main Dashboard hides the window when `minimize_to_tray` is enabled; process and tray remain alive.
- Explicit `Exit Furina` stops background telemetry task and terminates process cleanly.
- Quick Control Panel state synchronization: profile changes in Quick Control update Main Dashboard and vice versa via Rust `AppState` events.
- Quick Control does not open duplicate windows on repeated tray clicks.
- Taskbar / multi-monitor positioning stays inside valid screen work area.
