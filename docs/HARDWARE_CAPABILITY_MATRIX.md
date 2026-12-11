# Hardware Capability Matrix — ASUS Vivobook 16 (`V3607VU_V3607VU`)

> **Rule:** Never claim a hardware capability is `SUPPORTED` until verified on the physical target laptop. Unverified firmware/EC writes remain locked (`UNSUPPORTED` / `UNKNOWN`).

## 1. Verified Target Baseline (`ASUSTeK COMPUTER INC.` / `V3607VU_V3607VU`)

| Attribute | Verified Value |
|---|---|
| Manufacturer | `ASUSTeK COMPUTER INC.` |
| Model | `ASUS Vivobook 16 V3607VU_V3607VU` |
| BIOS Version | `V3607VU.305` |
| Processor | `Intel(R) Core(TM) 5 210H` |
| GPUs | `NVIDIA GeForce RTX 4050 Laptop GPU` + `Intel(R) Graphics` |
| RAM | 16 GB |
| Battery Device | `X350052` (Full charge capacity `53,548 mWh` observed) |
| Internal Panel | `DISPLAY\CSW164D` (`WmiMonitorBrightness` + `WmiMonitorBrightnessMethods` present) |
| OS | Windows 11 Home Single Language (Build 26300, 64-bit) |

---

## 2. Capability Matrix (Current Live Implementation)

| Capability ID | Feature | Source API | Hardware Status (V3607VU) | Notes / Fallback |
|---|---|---|---|---|
| `system.identity.read` | Model, BIOS, CPU, RAM, OS, GPUs | Windows Registry + `GlobalMemoryStatusEx` + `EnumDisplayDevicesW` | `SUPPORTED` | Live read-only |
| `cpu.usage.read` | System-wide CPU load % | Win32 `GetSystemTimes` | `SUPPORTED` | Live delta calculation |
| `cpu.temperature.read` | CPU package temperature & RAPL power | Windows user-mode | `UNSUPPORTED` | `MSAcpi_ThermalZoneTemperature` empty without ring0 driver; shows `Not available` |
| `cpu.power_policy.write` | Power Plan & Windows 11 Power Mode Overlay | `powrprof.dll` (`PowerSetActiveScheme` + `PowerSetActiveOverlayScheme`) | `SUPPORTED` | Verified Power Plans (`Balanced`, `High performance`) & Overlay GUIDs |
| `cpu.power_limit.write` | CPU PL1 / PL2 watt limits | Platform / Firmware | `UNKNOWN` | Disabled until a safe documented API exists |
| `gpu.telemetry.read` | RTX 4050 temp, usage, clock, power draw | NVIDIA `nvml.dll` | `SUPPORTED` | Verified via `nvml.dll` / `nvidia-smi` (`61°C, 4%, 1605 MHz, 11.76W`) |
| `gpu.power_limit.write` | GPU TGP / power target | NVIDIA NVML | `UNSUPPORTED` | NVML reports `[N/A]` on RTX 4050 Laptop GPU; locked |
| `fan.rpm.read` | CPU & GPU fan RPM telemetry | `AsusAtkWmi_WMNB::DSTS(0x00110013/14)` (Read-Only) | `SUPPORTED` | Verified present (`0x00010020` = 3200 RPM, `0x0001001E` = 3000 RPM) |
| `fan.profile.write` | Switch Silent / Standard / Performance preset | `AsusAtkWmi_WMNB::DSTS(0x00120075)` | `UNSUPPORTED` | `DSTS(0x00120075)` returned `0xFFFFFFFE`; use MyASUS |
| `fan.curve.write` | Manual fan curve | Safety policy | `UNSUPPORTED` | Raw EC writes prohibited |
| `battery.telemetry.read` | Charge %, AC/DC state, capacity, health, charge/discharge watts | `GetSystemPowerStatus` + `root\wmi` `BatteryStatus` / `BatteryStaticData` / `BatteryFullChargedCapacity` | `SUPPORTED` | Verified live (`PowerOnline`, `DischargeRate`, `FullChargedCapacity`) |
| `battery.charge_limit.write` | 60% / 80% / 100% charge threshold | `AsusAtkWmi_WMNB::DSTS(0x00120057)` | `UNKNOWN` | Returned `0x01890000` (present bit 0); use MyASUS Battery Care |
| `display.internal_brightness.write` | Read & write internal panel brightness | `WmiMonitorBrightness` + `WmiMonitorBrightnessMethods::WmiSetBrightness` | `SUPPORTED` | Verified read/write |
| `display.external_brightness.write` | External monitor brightness over DDC/CI | Win32 `dxva2.dll` (`GetMonitorBrightness` / `SetMonitorBrightness`) | `SUPPORTED` (when DDC/CI monitor attached) / `UNSUPPORTED` otherwise | Evaluated per attached monitor |
| `system.autostart.write` | Start with Windows | `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` | `SUPPORTED` | Launches minimized to tray (`--minimized`) |

---

## 3. Native Slint V2 Migration Readiness (Phase A–B Notes)

| Provider / Capability | Slint V2 Reuse Plan | Resource Optimization Target |
|---|---|---|
| `WindowsHardwareProvider` (`real.rs`) | Reuse 100% of trait implementations | Instantiate lazily when Quick Panel or Dashboard opens; skip polling in tray-only mode |
| WMI (`wmi.rs`: brightness, battery, ASUS `DSTS` fan RPM) | Reuse read/write logic | Reuse 1 `IWbemServices` connection per polling cycle on a dedicated worker thread (`spawn_blocking`), never 4 connections/tick |
| Display / DDC-CI (`system.rs`) | Reuse `EnumDisplayDevicesW` & `dxva2.dll` | Cache monitor paths and probe DDC/CI only on Display tab or device-change, not every 1.5s |
| Power Plans (`power.rs`) | Reuse `PowerSetActiveScheme` + overlay | Fix `FreeLibrary` leak on `powrprof.dll` in Phase C |
| System Tray (`SystemTrayIcon`) | Native Slint 1.19 `SystemTrayIcon` | Zero WebView2 child processes; verified 15.38 MB Working Set in tray-only PoC |
