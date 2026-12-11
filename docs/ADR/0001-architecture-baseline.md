# ADR 0001: Architecture Baseline for Furina Control Center

- **Date:** 2026-12-10
- **Status:** Accepted

## Context
Furina Control Center needs a desktop dashboard and a lightweight Windows notification area Quick Control Panel, with strict safety boundaries around hardware access, SQLite persistence, and single-source-of-truth state synchronization.

## Decisions
1. **Use Rust (`rusqlite` with `bundled` SQLite) for persistence instead of `tauri-plugin-sql`**:
   - Keeps all SQL queries, migrations, and input validation inside Rust.
   - Eliminates raw SQL exposure from the WebView and allows fast, deterministic `cargo test` runs with `:memory:` databases without a WebView host.
2. **Use `MockHardwareProvider` for Phases 1–2**:
   - Real hardware capabilities on `ASUS Vivobook 16 V3607VU_V3607VU` (BIOS `V3607VU.305`) are marked `UNKNOWN` or read-only `SUPPORTED` in `HARDWARE_CAPABILITY_MATRIX.md` until verified in Phase 3/4.
   - All mock telemetry and controls must display a `DEMO` indicator in the UI.
3. **Single User-Mode Tauri Process with Shared `AppState`**:
   - Both the `main` window and `quick-panel` window communicate with Rust over typed Tauri IPC commands and subscribe to shared `furina://state-changed` / `furina://telemetry` events.
   - No Windows Service, kernel driver, or raw EC writes are introduced in this baseline.
