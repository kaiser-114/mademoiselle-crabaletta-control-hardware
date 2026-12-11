# Mademoiselle Crabaletta Control Hardware

Native Windows desktop hardware monitoring, profile management, and system-tray Quick Control utility built in **pure Rust + Slint 1.19 + SQLite** (zero WebView2 / Chromium / Node.js runtime).

---

## Workspace Layout

- `crates/furina-core/` — Domain models, validation, capability registry, SQLite persistence (`rusqlite`), Profile Engine, and Windows/NVML/WMI hardware providers.
- `apps/furina-desktop/` — Native Slint UI (`DashboardWindow`, `QuickPanelWindow`, `FurinaTray` `SystemTrayIcon`), on-demand telemetry scheduler, and single-instance launcher (`furina-control-center.exe`).
- `docs/` — Architecture, hardware capability matrix, migration plan, resource benchmark, and audit reports.

---

## Quick Start & Verification

```powershell
# Format, lint, and run all workspace tests
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace

# Build native release executable
cargo build --release --bin furina-control-center
```

Release binary: `target/release/furina-control-center.exe`
- Default launch: opens Dashboard (or starts tray-only if `--minimized` / `--tray-only` / *Start minimized* is active).
- `--mock`: runs against `MockHardwareProvider` (`DEMO` mode) for hardware-independent testing.
