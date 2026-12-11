# Furina Control Center

> **Project specification — product design, requirements, and technical architecture**  
> Status: Initial design baseline  
> Target: ASUS V16 laptop, Windows 11, NVIDIA GeForce RTX 4050, 16 GB RAM (exact ASUS SKU/BIOS revision must be detected before hardware-specific implementation)  
> Primary implementation language: Rust

---

## 1. Product Vision

**Furina Control Center** is a Windows desktop hardware-control application inspired by the dashboard experience of ASUS Armoury Crate. It provides one place to monitor the laptop, manage performance profiles, configure display brightness, inspect connected monitors, manage battery behavior, and use supported ASUS cooling/power controls.

The product must be more than a visual dashboard. Every control must be connected to a real operating-system or hardware capability, verified on the target laptop, and report whether an operation succeeded.

### Main product goals

1. Provide an Armoury Crate-style dark dashboard with a polished gaming-device aesthetic.
2. Keep Furina running in the Windows notification area so common actions remain available without opening the main window.
3. Support quick switching between Power Saver, Balanced, Performance, and user-defined profiles.
4. Monitor CPU, GPU, memory, battery, temperature, power, fan, and display data when a reliable provider exposes them.
5. Control internal and external display brightness where supported.
6. Integrate ASUS fan and battery features through verified vendor interfaces only.
7. Provide safe power-budget and thermal-target policies without bypassing firmware protections.
8. Store profiles locally and work offline for all core functions.

### Non-goals for the first release

- Replacing BIOS/UEFI, ASUS firmware, chipset drivers, NVIDIA drivers, or Windows power management.
- Writing a custom kernel driver.
- Directly writing undocumented Embedded Controller (EC) registers.
- Disabling thermal throttling, over-temperature protection, battery protection, or firmware safety limits.
- Claiming universal support for manual fan curves, CPU PL1/PL2, GPU TGP, or charging thresholds before the target device exposes a verified interface.
- Cloud accounts, telemetry upload, remote control, or mandatory internet access.

---

## 2. Target Environment and Hardware Discovery

### Known target context

- Laptop family: ASUS V16.
- GPU: NVIDIA GeForce RTX 4050 Laptop GPU.
- RAM: 16 GB.
- OS target: Windows 11.
- Exact model/SKU, BIOS version, CPU SKU, AC adapter identity, monitor model, and available ASUS control interface: **must be discovered at runtime**.

ASUS publishes more than one V16 V3607 configuration. The application must not infer the exact SKU from the marketing name alone. It must identify the product through SMBIOS/WMI and record the BIOS version before selecting a hardware provider.

### Hardware capability discovery

At startup, create a `DeviceCapabilities` inventory. Each capability has:

- `supported`: whether the provider has verified support.
- `available`: whether the hardware/driver is currently present.
- `controllable`: whether a write operation is supported.
- `source`: Windows API, ASUS provider, NVIDIA provider, or another validated source.
- `confidence`: `verified`, `best_effort`, or `unavailable`.
- `reason`: human-readable explanation when unsupported.

Example capability identifiers:

- `cpu.temperature.read`
- `cpu.power.read`
- `cpu.power_limit.write`
- `gpu.temperature.read`
- `gpu.power.read`
- `gpu.power_limit.write`
- `fan.profile.read`
- `fan.profile.write`
- `fan.rpm.read`
- `fan.curve.write`
- `battery.health.read`
- `battery.charge_limit.write`
- `display.internal_brightness.write`
- `display.external_brightness.write`
- `monitor.edid.read`

The UI must hide or disable unsupported controls and explain why. Never display a working-looking slider when the provider cannot apply its value.

---

## 3. UX and Visual Design

### Design direction

Use an Armoury Crate-inspired desktop layout, but create original Furina branding and assets. Do not copy ASUS logos, Armoury Crate icons, or proprietary artwork.

**Visual character:** premium gaming utility, dark surfaces, clear system status, restrained glow, strong numeric telemetry, and fast access to primary actions.

Suggested palette:

| Token | Suggested value | Purpose |
|---|---|---|
| `bg-root` | `#0B0F16` | Main application background |
| `bg-sidebar` | `#101722` | Navigation/sidebar |
| `bg-panel` | `#151E2B` | Cards and panels |
| `bg-panel-hover` | `#1C2939` | Hover/selected panel |
| `accent-primary` | `#66B8FF` | Primary actions and active state |
| `accent-secondary` | `#8B83FF` | Secondary accent |
| `state-success` | `#4CCB91` | Healthy/connected |
| `state-warning` | `#F2B85B` | Warning/near target |
| `state-danger` | `#F06A75` | Critical/error |
| `text-primary` | `#F3F6FC` | Main text |
| `text-muted` | `#93A1B5` | Secondary text |

Use subtle gradients and glow only for active profile cards or important status indicators. Prioritize readability over effects.

### Main window layout

Desktop layout:

```text
┌─────────────────────────────────────────────────────────────────────┐
│ Furina Control Center                          Device • Settings  _ □ X│
├───────────────┬─────────────────────────────────────────────────────┤
│ Overview      │ Overview                                             │
│ Performance   │ ┌──────────┐ ┌──────────┐ ┌──────────┐ ┌───────────┐ │
│ Cooling       │ │ CPU      │ │ GPU      │ │ Memory   │ │ Battery   │ │
│ Display       │ │ Temp/Use │ │ Temp/Use │ │ Used     │ │ Charge    │ │
│ Battery       │ └──────────┘ └──────────┘ └──────────┘ └───────────┘ │
│ Profiles      │                                                     │
│ Device Info   │ Current profile / quick mode cards                  │
│ Settings      │                                                     │
│               │ Power graph • Thermal graph • Fan telemetry         │
│               │                                                     │
└───────────────┴─────────────────────────────────────────────────────┘
```

### Main navigation and pages

#### 3.1 Overview

- Device connection and model identity.
- Current active profile and power source (AC/battery).
- CPU/GPU temperature, load, clocks, and power when available.
- RAM usage and battery charge.
- Fan RPM only when a reliable sensor exists.
- Recent power/temperature graphs.
- Warnings and capability status.
- Shortcut to the active profile and quick actions.

#### 3.2 Performance

- Profile selector: Power Saver, Balanced, Performance, Custom.
- CPU policy: Windows power mode/EPP and supported processor policy settings.
- CPU power limits only when a verified platform API/provider exposes them.
- GPU selection/power controls only when exposed by the driver/vendor API.
- Separate AC and battery policy values.
- Power Budget Manager with source rating, software budget, reserve, estimated load, and warning state.
- Restore profile defaults.

#### 3.3 Cooling

- OEM cooling presets when discoverable (for example Quiet/Standard/Performance or the exact preset names exposed by the machine).
- Live fan telemetry when available.
- Custom fan curve editor only when verified writable fan control exists.
- Full-speed mode only if supported and exposed by the verified provider.
- Show the active control source and whether ASUS firmware is currently controlling the fan.

#### 3.4 Display

- Separate card for the internal panel and every detected external display.
- Brightness slider for each controllable display.
- Optional linked-brightness mode.
- Current resolution, refresh rate, orientation, HDR status, color depth, manufacturer, model, and EDID details when available.
- DDC/CI status for external monitors.
- Do not offer brightness/contrast controls when a monitor or connection path does not support them.

#### 3.5 Battery

- Charge percentage, charging/discharging state, AC adapter state, design capacity, full-charge capacity, and estimated time when exposed by Windows/provider APIs.
- Battery Saver profile.
- Battery health/charge threshold options only through a verified ASUS/vendor interface.
- Presets such as 60%, 80%, and 100% are presentation options, not guaranteed hardware values. Populate only thresholds actually supported by the device.
- Manual “Full Charge” override with an optional expiry/return-to-previous-limit behavior if supported.

#### 3.6 Profiles

- Unlimited named profiles stored locally.
- Duplicate, rename, edit, delete, import, and export.
- Each profile stores AC and battery policies separately.
- Optional conditions: AC connected/disconnected, application/game detected, or user-selected manual mode.
- Conflict resolution: user manual selection takes priority until the user clears the manual override or a configured rule explicitly supersedes it.

#### 3.7 Device Information

- System model, motherboard/product ID, BIOS/UEFI version, CPU, GPUs, RAM, storage, battery, AC adapter, internal panel, external monitors, Windows version, driver versions, and discovered hardware capabilities.
- Provide a copy/export diagnostic report with serial numbers and sensitive identifiers redacted by default.

#### 3.8 Settings

- Start with Windows.
- Minimize to tray / close-to-tray behavior.
- Start minimized.
- Tray quick panel settings.
- Telemetry refresh interval and graph retention.
- Theme and UI preferences.
- Logging level and diagnostics export.
- Restore defaults.

---

## 4. Windows Notification Area / Hidden Icons Experience

### Required behavior

Furina must remain available from the Windows notification area (system tray) after the main window is hidden or closed.

Important Windows behavior: Furina can register and maintain a tray icon, but Windows controls whether that icon is always visible next to the clock or placed inside the **Hidden icons** overflow panel. The user controls this behavior through Windows taskbar settings. The application must not claim it can force Windows to place the icon in the overflow panel.

### Tray icon interactions

- Left-click: open or close the compact Furina Quick Panel.
- Right-click: show a native context menu.
- Double-click (if supported consistently): open the main dashboard.
- Close button on the main window: hide the window to tray by default; do not terminate the process.
- Explicit `Exit Furina` command in the tray menu: gracefully stop background polling and exit.
- Single-instance behavior: launching Furina a second time should focus the existing main window rather than create a second process/UI instance.

### Compact Quick Panel

The Quick Panel should be a small, lightweight, dark popover/window, not a miniature version of the full dashboard.

```text
┌──────────────────────────────────────────┐
│ FURINA CONTROL CENTER              ⚙  ↗  │
│ Connected • AC Power                     │
├──────────────────────────────────────────┤
│ ACTIVE PROFILE                           │
│ [ Power Saver ] [ Balanced ]             │
│ [ Performance ] [ Custom ]               │
├──────────────────────────────────────────┤
│ CPU  62°C     GPU  55°C      Battery 80% │
├──────────────────────────────────────────┤
│ Brightness                         70%   │
│ ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━   │
│ Cooling mode: [ Standard ▼ ]             │
│ Battery mode: [ Balanced ▼ ]             │
├──────────────────────────────────────────┤
│ Open Dashboard                   Exit    │
└──────────────────────────────────────────┘
```

Quick Panel contents:

1. Active profile buttons: Power Saver, Balanced, Performance, Custom, plus user favorites.
2. AC/battery state.
3. CPU/GPU temperature if available.
4. Battery percentage.
5. Laptop brightness slider.
6. Cooling preset selector if controllable.
7. Battery/charging mode selector if supported.
8. Open dashboard and exit actions.

The Quick Panel must show clear pending/success/failure feedback for each action. Do not optimistically change the active profile label before the backend confirms application.

### Tray implementation notes

- Use Tauri 2 system tray APIs from Rust (`TrayIconBuilder`) and the `tray-icon` feature.
- Use a native tray menu for the robust first implementation.
- Implement the custom Quick Panel as a separate Tauri window with a compact, frameless design. Positioning relative to the tray should be tested on Windows taskbars, multiple monitors, different DPI scales, and taskbar positions.
- Use a single application state as the source of truth for both the main UI and Quick Panel.
- Keep the tray icon alive while the main window is hidden.
- Add a Windows startup option only after normal startup/shutdown behavior is reliable.

---

## 5. Functional Requirements and Hardware Semantics

### 5.1 Profiles and policy model

Built-in profiles:

| Profile | Intent | Default policy direction |
|---|---|---|
| Power Saver | Maximize battery runtime | Lower performance preference, reduce optional GPU use, reduce display brightness |
| Balanced | Daily general use | Balanced Windows power policy and OEM automatic cooling |
| Performance | Favor sustained performance | Performance-focused policy and stronger OEM cooling preset where available |
| Custom | User-defined | Use explicitly saved settings and validate every capability before applying |

Each profile has:

- `ac_policy`
- `battery_policy`
- `display_policy`
- `cooling_policy`
- `battery_policy`
- `thermal_policy`
- `automation_rules`

Never interpret the word “Performance” as permission to exceed OEM limits. A profile is a policy request; the provider decides which safe controls are available.

### 5.2 Power Budget Manager

The product should expose a power model that distinguishes:

- AC adapter rated output (source capacity).
- Estimated system load.
- CPU/GPU component power telemetry.
- Battery charge/discharge rate.
- Software-managed CPU/GPU power budgets, if writable.
- Reserve margin for transient loads and conversion losses.

Suggested policy:

```text
available_budget = verified_adapter_capacity - safety_reserve
estimated_system_load = cpu_estimate + gpu_estimate + display_and_other_estimate

if estimated_system_load approaches available_budget:
    reduce adjustable CPU/GPU budgets in configured order
    show a warning if providers cannot apply the requested reduction
```

The application must not claim that component power values are equal to wall-input power. The adapter rating is not a live wattmeter. The battery can buffer short load peaks, and conversion losses exist. Therefore, the software can enforce a **conservative configured budget where supported**, but it cannot guarantee that instantaneous total output is never greater than adapter input under every transient condition.

If adapter capacity cannot be verified, switch to conservative/automatic behavior and label the source capacity as unknown. Never assume a particular adapter rating based only on the laptop family name.

### 5.3 Thermal policy

Separate two concepts:

- **User thermal target (soft target):** a policy threshold used to reduce adjustable power, request stronger supported cooling, and show warnings.
- **Hardware safety limit:** the CPU/GPU/firmware protection boundary. It is read-only from Furina's perspective and must never be disabled or raised by the application.

Example behavior when the CPU approaches a user target:

1. Verify current telemetry and sensor freshness.
2. Request a stronger OEM cooling preset if supported.
3. Reduce adjustable CPU power/performance preference if supported.
4. Reassess load and temperature.
5. Display a warning if the target cannot be met.
6. Leave firmware thermal throttling and emergency protection untouched.

### 5.4 Fan control

Priority order:

1. Verified ASUS/OEM supported fan profile API.
2. Verified documented platform interface discovered during hardware qualification.
3. Read-only fan telemetry, if available.
4. Otherwise, show “OEM automatic control” and do not expose manual fan-speed writes.

Do not write undocumented EC registers or copy EC offsets from another ASUS model. EC maps and firmware behavior can vary by SKU and BIOS revision.

### 5.5 Battery control

- Use Windows battery status APIs for read-only charge/state telemetry.
- Use ASUS/vendor interface for charge thresholds only if the exact target SKU and firmware support it.
- If the threshold API is unavailable, show health status and instructions to use the OEM utility/BIOS rather than simulating a slider.
- Battery Saver policy may adjust Windows power settings and Furina-managed display/GPU policy, but must not disable OS safety behavior.

### 5.6 Display control

- Internal display: use appropriate Windows monitor brightness interfaces/WMI where supported.
- External display: use Windows Monitor Configuration APIs over DDC/CI where supported by monitor, cable, dock, and GPU path.
- Monitor information: use DisplayConfig/SetupAPI/EDID sources and correlate physical monitors with active display paths.
- Treat brightness support and monitor identification as separate capabilities.
- Handle multiple identical monitors by stable display-path/EDID identity, not by model name alone.

---

## 6. Proposed Technical Architecture

### High-level architecture

```text
┌───────────────────────────────────────────────────────────────┐
│                    React + TypeScript UI                       │
│ Main Dashboard • Quick Panel • Settings • Graphs • Profiles    │
└──────────────────────────────┬────────────────────────────────┘
                               │ Tauri IPC (typed commands/events)
┌──────────────────────────────▼────────────────────────────────┐
│                       Rust Application Core                    │
│ App State • Command Layer • Profile Engine • Policy Engine     │
│ Scheduler • Safety Controller • Capability Registry            │
└──────────────────────────────┬────────────────────────────────┘
                               │ Traits / typed domain interfaces
┌──────────────────────────────▼────────────────────────────────┐
│                  Hardware Abstraction Layer                    │
│ Windows Power • Display • Battery • Sensor • GPU • ASUS        │
└──────────────────────────────┬────────────────────────────────┘
                               │
┌──────────────────────────────▼────────────────────────────────┐
│ Windows APIs • WMI • DDC/CI • NVIDIA APIs • ASUS interfaces     │
│ Windows Power Management • Firmware/OEM-supported controls     │
└───────────────────────────────────────────────────────────────┘

                 ┌──────────────────────────┐
                 │ Local Persistence       │
                 │ SQLite + config files   │
                 └──────────────────────────┘
```

### Recommended stack

| Area | Technology | Notes |
|---|---|---|
| Desktop shell | Tauri 2 | Native desktop shell, Rust backend, tray support |
| Frontend | React + TypeScript | Dashboard and Quick Panel UI |
| Styling | Tailwind CSS or CSS Modules | Use a token-based design system |
| UI components | shadcn/ui adapted to Tauri | Keep native-feeling, keyboard-accessible controls |
| Rust async | Tokio | Polling, background tasks, controlled async operations |
| Windows API | `windows` / `windows-sys` crates | Use focused feature flags and safe wrappers |
| Serialization | Serde | IPC payloads and profile data |
| Database | SQLite with migrations | Profiles, settings, history, capability snapshots |
| Logging | `tracing` + rolling file appender | Structured local diagnostics |
| NVIDIA | NVML where available | Optional GPU telemetry provider; verify installed driver/runtime compatibility |
| Testing | Rust unit/integration tests + frontend tests | Add hardware-independent mock providers |

Use current stable versions at implementation time. Pin dependency versions and validate APIs against their current documentation rather than copying old examples.

### Proposed repository structure

```text
furina-control-center/
├── .agents/
│   └── skills/                       # Project-level Antigravity skills
├── docs/
│   ├── DESIGN_ARCHITECTURE.md
│   ├── HARDWARE_CAPABILITY_MATRIX.md
│   ├── ADR/                           # Architecture Decision Records
│   └── TEST_PLAN.md
├── src/
│   ├── app/
│   ├── components/
│   ├── features/
│   │   ├── overview/
│   │   ├── performance/
│   │   ├── cooling/
│   │   ├── display/
│   │   ├── battery/
│   │   ├── profiles/
│   │   └── device-info/
│   ├── hooks/
│   ├── services/                     # Typed frontend IPC clients only
│   ├── styles/
│   └── main.tsx
├── src-tauri/
│   ├── Cargo.toml
│   ├── tauri.conf.json
│   ├── capabilities/
│   ├── icons/
│   └── src/
│       ├── main.rs
│       ├── app.rs
│       ├── commands/
│       ├── domain/
│       │   ├── device.rs
│       │   ├── profile.rs
│       │   ├── telemetry.rs
│       │   ├── power.rs
│       │   ├── thermal.rs
│       │   └── display.rs
│       ├── core/
│       │   ├── capability_registry.rs
│       │   ├── profile_engine.rs
│       │   ├── policy_engine.rs
│       │   ├── safety_controller.rs
│       │   ├── scheduler.rs
│       │   └── event_bus.rs
│       ├── providers/
│       │   ├── windows/
│       │   │   ├── power.rs
│       │   │   ├── display.rs
│       │   │   ├── battery.rs
│       │   │   └── system_info.rs
│       │   ├── nvidia/
│       │   │   └── telemetry.rs
│       │   ├── asus/
│       │   │   ├── discovery.rs
│       │   │   ├── cooling.rs
│       │   │   └── battery.rs
│       │   └── mock/
│       ├── tray/
│       │   ├── icon.rs
│       │   ├── menu.rs
│       │   └── quick_panel.rs
│       ├── storage/
│       ├── diagnostics/
│       └── error.rs
├── tests/
├── .gitignore
├── README.md
└── LICENSE
```

### Provider interface design

Every hardware provider should implement a small, typed contract. Do not let UI code call Windows APIs directly.

Example conceptual traits:

```rust
trait CapabilityProvider {
    fn discover(&self) -> Result<Vec<Capability>, ProviderError>;
}

trait TelemetryProvider {
    async fn read_snapshot(&self) -> Result<TelemetrySnapshot, ProviderError>;
}

trait ProfileControlProvider {
    async fn apply_policy(&self, request: &PolicyRequest)
        -> Result<ApplyReport, ProviderError>;
}

trait DisplayProvider {
    async fn enumerate_displays(&self) -> Result<Vec<DisplayInfo>, ProviderError>;
    async fn set_brightness(&self, display_id: &DisplayId, value: u8)
        -> Result<ApplyReport, ProviderError>;
}
```

The final traits should be adjusted after the domain model is designed. Prefer explicit capability-specific traits over one enormous trait with dozens of optional methods.

### IPC design

- Frontend may request a domain action such as `activate_profile`, `set_display_brightness`, or `refresh_device_snapshot`.
- Rust validates the request, checks the capability registry, checks safety constraints, then delegates to a provider.
- Rust returns an `ApplyReport` containing requested value, applied value (if observable), status, provider, timestamp, and diagnostic reason.
- Events send telemetry snapshots and state changes to the frontend.
- Never expose arbitrary shell execution or generic “write hardware register” IPC commands.

---

## 7. Process Model, Privileges, and Security

### Initial process model

> **V2 Update:** See [`FURINA_ARCHITECTURE_V2.md`](FURINA_ARCHITECTURE_V2.md#3-throttlestop-inspired-execution--power-control-model) for the pure Rust + Slint single-process V2 model, Windows `SUB_PROCESSOR` PowerCfg controls (`PROCTHROTTLEMAX`, `PERFBOOSTMODE`, `PERFEPP`), and optional user-initiated UAC elevation (`ShellExecuteW("runas")`) with a strict ban on `WinRing0` and raw EC writes.

Start with one user-mode process:

- Main window and Quick Panel share a Rust-managed state.
- Background polling continues while the main window is hidden.
- Use Windows APIs and device interfaces that do not require elevation wherever possible.
- Ask for elevation only for a specific operation if it is genuinely required and the operation has a verified contract.

### Optional privileged service — later decision

Do not start with a Windows service or custom driver by default. First prove which controls are possible from a normal user process. If a vendor interface truly requires elevation, consider a separate minimal Windows service in a later phase.

If a service becomes necessary:

- Keep its command set narrow and typed.
- Use a secured local IPC endpoint (for example, named pipes with an explicit ACL).
- Validate caller identity and every request.
- Do not expose raw EC/MSR/PCI writes.
- Log every privileged action.
- Provide a safe stop/recovery path.

### Security rules

- Use Tauri v2 capabilities/permissions with least privilege.
- Keep frontend IPC commands allowlisted.
- Do not expose unrestricted shell/process/file APIs to the webview.
- No network listener by default.
- No cloud telemetry by default.
- Store no secrets unless a later feature requires them.
- Validate every numerical setting and clamp it to a provider-defined safe range.
- Never trust values coming from the UI without Rust-side validation.
- Avoid `unsafe` outside small reviewed Windows FFI/provider modules.

---

## 8. Data Model and Persistence

Suggested SQLite entities:

- `profiles`: id, name, description, is_builtin, created_at, updated_at.
- `profile_policies`: profile_id, power_source, cpu_policy_json, gpu_policy_json, cooling_policy_json, display_policy_json, battery_policy_json, thermal_policy_json.
- `app_settings`: key, value_json, updated_at.
- `capability_snapshots`: id, device_fingerprint, captured_at, capabilities_json.
- `telemetry_samples`: timestamp, sensor_id, value, unit, quality, provider.
- `action_history`: timestamp, action, requested_value, applied_value, provider, status, error_code.

Do not persist high-frequency raw telemetry forever. Use a bounded retention policy and aggregate graph data. Profiles and settings must remain available offline.

### Built-in profiles are templates

Built-in profiles should be immutable templates in application code. Users may duplicate them and save custom variants. If a built-in definition changes in a future release, preserve user-created profiles.

---

## 9. Reliability and Safety Requirements

1. **Fail safe:** if a provider fails, do not invent a successful state; keep OEM/Windows automatic behavior where possible.
2. **Rollback:** if a multi-step profile activation partially fails, attempt to restore the previous known policy and report both the failure and rollback outcome.
3. **Fresh telemetry:** mark readings stale if older than the expected refresh window.
4. **No silent clamps:** show when the requested value is clamped or unsupported.
5. **Firmware safety:** never defeat OEM thermal or battery protection.
6. **Single source of truth:** profile state is maintained by Rust, not separately in React state and tray state.
7. **Conflict detection:** detect when MyASUS or another utility changes an OEM-controlled mode, where observable. Avoid fighting another control application in a loop.
8. **Exit recovery:** stop polling, persist settings, and return supported controls to a safe/automatic mode when appropriate. Do not reset controls blindly if firmware owns the policy.
9. **Diagnostics:** log provider identity, action result, error code, and timestamp without logging sensitive serial numbers by default.
10. **Mock mode:** all UI development must work using mock providers on machines without the target hardware.

---

## 10. Implementation Roadmap

### Phase 0 — Discovery and proof of compatibility

Deliverables:

- Detect exact product SKU, CPU, GPU, BIOS, Windows build, battery, AC adapter, and displays.
- Produce `HARDWARE_CAPABILITY_MATRIX.md`.
- Verify available read-only sensor APIs.
- Verify ASUS cooling and battery control interfaces for the exact SKU/BIOS.
- Verify monitor brightness control on internal and external displays.
- Do not attempt undocumented EC writes.

**Exit criterion:** a capability matrix with evidence for every planned hardware control.

### Phase 1 — Desktop shell and tray foundation

Deliverables:

- Tauri 2 + React + TypeScript + Rust project scaffold.
- Original Furina visual system and navigation.
- Single-instance behavior.
- System tray icon, native context menu, close-to-tray, startup preference.
- Compact Quick Panel with mock profile state.

**Exit criterion:** application stays alive in the tray, hides/restores the main window reliably, and switches mock profiles from the Quick Panel.

### Phase 2 — Device information and read-only monitoring

Deliverables:

- Device identity and Windows system information.
- CPU/GPU/RAM/battery telemetry where supported.
- Monitor enumeration and EDID information.
- Read-only temperature/power/fan sensors where verified.
- Capability badges and diagnostics page.

**Exit criterion:** all readings identify their source, unit, freshness, and support status.

### Phase 3 — Display and Windows power policy

Deliverables:

- Internal brightness control.
- External brightness control through DDC/CI when supported.
- Profile persistence and AC/DC switching.
- Windows-supported power policy changes.
- Restore defaults and action history.

**Exit criterion:** changes apply, persist, recover after restart, and clearly report unsupported operations.

### Phase 4 — ASUS integration and battery controls

Deliverables:

- Verified ASUS/OEM cooling preset integration.
- Verified battery health/charge threshold integration if available.
- Vendor provider with model/BIOS gating.
- Conflict detection and fail-safe behavior.

**Exit criterion:** only controls verified on the exact target machine are enabled.

### Phase 5 — Advanced power and thermal policy

Deliverables:

- Power Budget Manager.
- CPU/GPU power controls only where supported.
- Soft thermal target and corrective policy.
- Custom fan curve only if the device exposes safe writable support.

**Exit criterion:** tests show safe rollback, no firmware-limit bypass, and meaningful behavior under load.

### Phase 6 — Polish and distribution

Deliverables:

- Installer and uninstall behavior.
- Windows startup option.
- Versioning and update strategy.
- Crash-safe persistence and logs.
- Accessibility, DPI, multi-monitor, and performance checks.
- Documentation and release checklist.

---

## 11. Testing Strategy

### Hardware-independent tests

- Profile serialization/deserialization.
- Profile activation order and rollback.
- Power budget arithmetic and safety reserve.
- Thermal policy state machine.
- Capability gating (unsupported control never reaches a provider).
- AC/DC switching and manual override priority.
- Stale telemetry handling.
- Quick Panel state synchronization.

### Windows integration tests

- Tray icon lifecycle and context menu.
- Single instance and close-to-tray.
- Startup registration and removal.
- Display enumeration across one/multiple monitors.
- DDC/CI error and unsupported monitor paths.
- WMI/Windows power API failure handling.
- DPI scaling and taskbar positioning.

### Hardware qualification tests

- Read-only baseline first.
- Confirm adapter identity and power source.
- Confirm sensor units and plausibility.
- Confirm ASUS mode changes via supported interface and observe actual system response.
- Confirm battery charge limit persists across reboot if supported.
- Confirm fan mode is not fought by MyASUS/firmware.
- Confirm thermal target only adjusts soft policy and does not alter firmware protections.

No write test should be run on an unknown model or with an unverified provider.

---

## 12. Antigravity Development Setup

### Recommended project instructions

Keep these rules in the repository's Antigravity workspace instructions/rules:

- Read `docs/DESIGN_ARCHITECTURE.md` before making architectural changes.
- Read `docs/HARDWARE_CAPABILITY_MATRIX.md` before adding or enabling hardware controls.
- Do not fake unsupported hardware features.
- Do not write raw EC registers, MSRs, PCI config, or firmware memory.
- Implement one provider at a time and include a mock provider.
- Every hardware change must have tests, validation, logging, and a rollback/fail-safe strategy.
- Keep UI components independent of Windows APIs; hardware access belongs in Rust providers.
- Do not add dependencies without checking maintenance, license, platform support, and security advisories.
- Run `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test`, and frontend lint/test commands before declaring a task complete.

### Suggested first Antigravity task

```text
Read docs/DESIGN_ARCHITECTURE.md and treat it as the project specification.
Do not implement real hardware writes yet.
First create a short implementation plan and a proposed repository structure.
Then scaffold the Tauri 2 + React + TypeScript + Rust application, create the Furina design tokens, main navigation, Overview page, and a mock-backed Quick Panel.
Implement the Windows system tray icon, single-instance behavior, close-to-tray behavior, and a native Exit command.
Keep all telemetry and hardware controls in mock mode until the exact ASUS SKU and hardware capability matrix are verified.
Before coding, list the relevant files you plan to create or modify and explain the implementation sequence.
```

---

## 13. Recommended GitHub Agent Skills and Developer Integrations

Antigravity supports project-level skills in `.agents/skills/`. A skill is a folder containing a `SKILL.md`; the agent can load it automatically when relevant. Keep only skills related to this codebase rather than installing a large unrelated collection.

### A. Highest-priority skills

| Repository | Skills to install | Why it helps |
|---|---|---|
| [full-stack-skills/tauri-skills](https://github.com/full-stack-skills/tauri-skills) | `tauri-app-system-tray`, `tauri-app-autostart`, `tauri-app-single-instance`, `tauri-app-planning`, `tauri-concept`, `tauri-ipc`, `tauri-security`, `tauri-app-develop`, `tauri-build` | Tauri 2 architecture, tray, startup, IPC, security, debugging, and packaging |
| [full-stack-skills/rust-skills](https://github.com/full-stack-skills/rust-skills) | `rust-stable`, `rust-api-design`, `rust-workspace`, `rust-concurrency`, `rust-testing`, `rust-unsafe-ffi`, `rust-code-review`, `rust-style-clippy`, `rust-dependencies` | Idiomatic Rust, module boundaries, safe concurrency, Windows FFI review, tests, and dependency hygiene |

Install selected Tauri skills into the current project:

```powershell
npx skills add full-stack-skills/tauri-skills --skill tauri-app-system-tray --yes
npx skills add full-stack-skills/tauri-skills --skill tauri-app-autostart --yes
npx skills add full-stack-skills/tauri-skills --skill tauri-app-single-instance --yes
npx skills add full-stack-skills/tauri-skills --skill tauri-app-planning --yes
npx skills add full-stack-skills/tauri-skills --skill tauri-concept --yes
npx skills add full-stack-skills/tauri-skills --skill tauri-ipc --yes
npx skills add full-stack-skills/tauri-skills --skill tauri-security --yes
npx skills add full-stack-skills/tauri-skills --skill tauri-app-develop --yes
npx skills add full-stack-skills/tauri-skills --skill tauri-build --yes
```

Install selected Rust skills:

```powershell
npx skills add full-stack-skills/rust-skills --skill rust-stable --yes
npx skills add full-stack-skills/rust-skills --skill rust-api-design --yes
npx skills add full-stack-skills/rust-skills --skill rust-workspace --yes
npx skills add full-stack-skills/rust-skills --skill rust-concurrency --yes
npx skills add full-stack-skills/rust-skills --skill rust-testing --yes
npx skills add full-stack-skills/rust-skills --skill rust-unsafe-ffi --yes
npx skills add full-stack-skills/rust-skills --skill rust-code-review --yes
npx skills add full-stack-skills/rust-skills --skill rust-style-clippy --yes
npx skills add full-stack-skills/rust-skills --skill rust-dependencies --yes
```

Review the installer output and verify the skills appear under the project's `.agents/skills/` directory or the Antigravity skill location configured for your environment. Restart/reload Antigravity if the new skills are not discovered.

### B. Optional developer tooling

- **GitHub MCP Server:** [github/github-mcp-server](https://github.com/github/github-mcp-server). Useful when the agent needs to inspect repository files, search code, manage issues/PRs, inspect Actions, or review security/Dependabot findings. Give it only the GitHub permissions required for the workflow. It is not required for local Rust compilation.
- **Rust Analyzer:** [rust-lang/rust-analyzer](https://github.com/rust-lang/rust-analyzer). IDE language intelligence, go-to-definition, references, refactoring, diagnostics, and integration with rustfmt/Clippy.
- **Windows bindings:** [microsoft/windows-rs](https://github.com/microsoft/windows-rs). Official Rust bindings for Windows APIs. This is a library/documentation dependency, not an Antigravity skill.
- **Rust CI:** [actions-rust-lang/setup-rust-toolchain](https://github.com/actions-rust-lang/setup-rust-toolchain). GitHub Actions setup with Rust toolchain, caching, and diagnostics support.

### C. How to add skills in Antigravity

Antigravity IDE can discover skills from:

- Workspace: `<project>/.agents/skills/<skill-folder>/`
- Global: `~/.gemini/config/skills/<skill-folder>/`

Use the workspace location for project-specific skills so they can be versioned with Furina. Antigravity's MCP server configuration can be managed through the MCP Servers interface or a workspace `.agents/mcp_config.json` file. Check the current Antigravity documentation before editing configuration manually.

Do not add an MCP server just because it is available. For Furina, GitHub MCP is useful for repository operations; the actual hardware-control implementation belongs in the local Rust application, not in MCP.

---

## 14. Architecture Decisions to Confirm During Discovery

These decisions remain intentionally open until the exact laptop is inspected:

1. Exact ASUS V16 SKU and motherboard/BIOS revision.
2. Exact CPU model and which CPU power policy controls are exposed.
3. Whether ASUS exposes a stable fan-profile control interface for this SKU.
4. Whether fan RPM sensors are readable.
5. Whether battery charge thresholds can be changed through a supported ASUS interface.
6. Which telemetry provider can report CPU/GPU temperature, power, and clocks reliably.
7. Whether the external monitor supports DDC/CI through its current cable/dock connection.
8. Whether any operation truly requires a separate privileged Windows service.

Do not mark these questions as supported until they have been tested on the physical target laptop.

---

## 15. Reference Links

- [ASUS V16 V3607 official specifications](https://www.asus.com/id/laptops/for-gaming/all-series/asus-v16-v3607/techspec/)
- [Tauri 2 — Create a Project](https://v2.tauri.app/start/create-project/)
- [Tauri 2 — System Tray](https://v2.tauri.app/learn/system-tray/)
- [Microsoft — Monitor Configuration / DDC/CI](https://learn.microsoft.com/en-us/windows/win32/monitor/monitor-configuration)
- [Google Antigravity — Agent Skills](https://antigravity.google/docs/skills/)
- [Google Antigravity — MCP](https://antigravity.google/docs/ide/mcp)
- [Tauri Skills repository](https://github.com/full-stack-skills/tauri-skills)
- [Rust Skills repository](https://github.com/full-stack-skills/rust-skills)
- [GitHub MCP Server](https://github.com/github/github-mcp-server)
- [Rust for Windows](https://github.com/microsoft/windows-rs)

---

**End of specification.**
