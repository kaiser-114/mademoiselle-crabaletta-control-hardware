# Furina Control Center — Migration Compatibility Report (Tauri 2 → Slint 1.19)

> Status: Phase A & B Complete (`src-tauri/` and `src/` remain intact until Phase E verification)

---

## 1. Compatibility Matrix by Subsystem

| Subsystem | Source Location (`src-tauri/src/`) | Compatibility | Migration Notes |
|---|---|---|---|
| **Domain Models** | `domain/{capability,device,profile,settings,telemetry}.rs` | **100% Compatible** | Pure Rust structs + Serde; zero Tauri dependency. |
| **Error Types** | `error.rs` | **95% Compatible** | Remove `IpcErrorPayload` / Tauri `Serialize` shim in Phase F; keep `FurinaError` directly. |
| **SQLite Persistence** | `storage/mod.rs` | **100% Compatible** | Uses `rusqlite` (`bundled`) with existing schema v1 (`furina.db` remains 100% backward-compatible with user data). |
| **Profile Engine & Validation** | `core/{validation,capability_registry,profile_engine}.rs` | **100% Compatible** | Pure Rust validation, capability gating, CRUD, import/export, and rollback logic. |
| **Hardware Providers** | `providers/{traits,mock,real,nvidia,windows/*}.rs` | **100% Compatible** | Pure Win32/WMI/NVML/Registry (`windows 0.62`, `winreg`). Fix `FreeLibrary`, single WMI session, and `GetLogicalProcessorInformationEx` during Phase C. |
| **State & Scheduler** | `core/{state,scheduler}.rs` | **Needs Adaptation** | Replace `tauri::AppHandle::emit` with Slint `Weak<DashboardWindow>` / `slint::invoke_from_event_loop`; pause polling when all windows are hidden. |
| **System Tray & Menu** | `tray/mod.rs` → `furina-slint-poc/ui/app.slint` | **Verified in PoC** | Slint `1.19.1` native `SystemTrayIcon` supports `icon`, `tooltip`, left-click `clicked()`, and reactive `Menu` / `MenuItem` / `MenuSeparator`. |
| **Window Lifecycle** | `lib.rs` → `furina-slint-poc/src/main.rs` | **Verified in PoC** | `slint::run_event_loop_until_quit()` + `on_close_requested -> HideWindow` + `quit_event_loop()` replaces Tauri `CloseRequested` & `app.exit(0)`. |
| **Single Instance** | `tauri-plugin-single-instance` → Win32 `CreateMutexW` | **Verified in PoC** | Named mutex `Local\FurinaSlintPocInstance` blocks duplicate processes; Phase C/D can add a lightweight named-pipe / HWND `WM_SHOW_FURINA` wake-up so relaunching focuses the Dashboard. |
| **Frontend UI** | `src/**/*.tsx` (React + Tailwind) | **Rewrite to `.slint`** | Port 8 dashboard pages + Quick Control Panel to `.slint` components in Phase D. |

---

## 2. Slint `1.19` Specific Findings from Phase A

1. **Software Renderer (`renderer-software`) + `SystemTrayIcon` works cleanly on Windows 11:**
   - Avoids loading OpenGL/ANGLE/Skia GPU driver DLLs into the tray process, keeping Working Set at **15.38 MB** (tray-only) and **33.74 MB** (dashboard).
2. **Single-Instance Window Focus Enhancement Needed in Phase D:**
   - PoC `CreateMutexW` prevents a second process from starting, whereas `tauri-plugin-single-instance` also brings the existing Dashboard window to the foreground. Phase D should pair the mutex with `FindWindowW` / a local message so launching a second time raises the existing window.
3. **Quick Panel Auto-Hide on Blur:**
   - Slint `Window` focus-loss detection (`WindowEvent::WindowActiveChanged` or Win32 focus hook) should be wired in Phase D so clicking outside Quick Panel hides it smoothly, matching V1 behavior.
