# Furina Control Center — Architecture V2 (Single-Process Rust + Slint)

## 1. Architectural Shift

```text
Legacy V1 (Tauri 2):
  furina-control-center.exe (Rust)
    └── WebView2 Host + msedgewebview2.exe (Renderer + GPU + Network/Utility processes)
          └── React + TypeScript UI  <--- JSON IPC / Events --->  Rust AppState

Target V2 (Pure Rust + Slint):
  furina-control-center.exe (Single Native Process)
    ├── ui/ (Slint compiled into Rust)
    │     ├── FurinaTray (SystemTrayIcon + native menu)
    │     ├── QuickPanelWindow (lazy/hidden frameless window)
    │     └── DashboardWindow (lazy/hidden main window)
    ├── tray_controller / ui_bridge (typed Rust callbacks + slint::invoke_from_event_loop)
    ├── core/ (AppState, ProfileEngine, CapabilityRegistry, Validation, On-Demand Scheduler)
    ├── storage/ (SQLite via rusqlite bundled)
    ├── domain/ (Device, Profile, Telemetry, Capability, Settings)
    └── providers/ (WindowsHardwareProvider: Win32/WMI/NVML/powrprof/dxva2 + MockHardwareProvider)
```

---

## 2. Module Responsibilities

1. **UI (`ui/*.slint`)**:
   - Declarative Slint markup compiled ahead-of-time to native Rust structs.
   - Zero runtime JS engine, zero DOM, zero WebView2 child processes.
2. **Tray & Window Lifecycle (`tray/`)**:
   - `slint::run_event_loop_until_quit()` keeps the single process alive in tray-only mode.
   - Startup creates `FurinaTray` immediately; `DashboardWindow` and `QuickPanelWindow` stay hidden until requested (or `DashboardWindow` is instantiated lazily on first open).
   - Closing `DashboardWindow` intercepts `CloseRequested` with `CloseRequestResponse::HideWindow` and signals the telemetry scheduler to pause immediately.
3. **On-Demand Telemetry Scheduler (`scheduler/`)**:
   - **Tray-only mode:** Telemetry polling is **stopped (`0` WMI/NVML polls/sec)** -> target near 0% idle CPU.
   - **Quick Panel open:** Lightweight polling (battery, GPU temp, brightness) only while visible.
   - **Dashboard open:** Full snapshot polling at configured interval (`polling_interval_ms`), reusing a single thread-local WMI connection and caching static display/EDID enumeration until display change or manual refresh.
4. **Application Core, Domain, Storage, Hardware Providers**:
   - Preserved from V1 with typed Rust calls (`Arc<AppState>`) replacing Tauri `#[tauri::command]` serialization and JSON IPC overhead.
   - Single Windows process with named mutex single-instance guard (`Local\FurinaControlCenterSingleInstance`).

---

## 3. ThrottleStop-Inspired Execution & Power Control Model

Furina Control Center adopts a 3-tier execution and power-control model inspired by ThrottleStop's lightweight tray-first footprint, while strictly preserving Windows security boundaries and hardware safety:

1. **Tier 1 — Lightweight Tray-First Process**:
   - Single native executable with lazy window instantiation (`DashboardWindow` and `QuickPanelWindow` are destroyed/dropped on close and trimmed via `SetProcessWorkingSetSize`), keeping tray-only memory near ~2 MB with 0% idle CPU.
2. **Tier 2 — Documented Windows `SUB_PROCESSOR` PowerCfg Control (User-Mode Safe)**:
   - Profile switching uses `powrprof.dll` (`PowerSetActiveScheme`, `PowerSetActiveOverlayScheme`) together with `PowerWriteACValueIndex` / `PowerWriteDCValueIndex` under `GUID_PROCESSOR_SETTINGS_SUBGROUP`:
     - `PROCTHROTTLEMAX` (`0..=100%`): Maximum processor state cap.
     - `PERFBOOSTMODE` (`0` Disabled / `2` Aggressive): Processor performance boost mode toggle.
     - `PERFEPP` (`0..=100`): Intel Speed Shift / Energy Performance Preference.
   - All values are validated and clamped in Rust before Win32 calls.
3. **Tier 3 — Optional UAC Elevation & Future Signed Driver Boundary**:
   - Standard user mode is the default. When elevated privileges are needed (e.g., future signed telemetry/MSR provider or system-wide power tuning), the user may explicitly trigger a standard Windows UAC elevation prompt (`ShellExecuteW` with `"runas"`).
   - **Prohibited paths:** UAC bypasses, `WinRing0`, unsigned kernel drivers, and raw undocumented Embedded Controller (EC) register writes are strictly forbidden. Any future MSR/RAPL/PL1-PL2 support must sit behind a dedicated capability trait backed only by a signed, vetted driver (e.g., `PawnIO` or vendor-signed interface) with explicit user consent.
