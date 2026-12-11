use std::sync::Mutex;

use chrono::Utc;

use crate::domain::capability::{
    CapabilityConfidence, CapabilityEntry, CapabilityStatus, DeviceCapabilities,
};
use crate::domain::device::{BatteryInfo, DeviceIdentity, DisplayInfo, PowerSource};
use crate::domain::profile::{ApplyReport, ApplyStatus, CoolingMode, PolicyBundle};
use crate::domain::telemetry::{SensorQuality, SensorReading, TelemetrySnapshot};
use crate::error::{FurinaError, FurinaResult};

use super::nvidia::NvmlReader;
use super::traits::{
    BatteryProvider, CapabilityProvider, DeviceInfoProvider, DisplayProvider,
    ProfileControlProvider, TelemetryProvider,
};
use super::windows::pawnio::{is_pawnio_installed, PawnIoIntelMsr};
use super::windows::power::{
    apply_windows_cpu_policy, read_real_battery, read_real_battery_with_wmi,
};
use super::windows::sensors::{CpuKernelTelemetry, PdhSensorReader};
use super::windows::system::{
    enumerate_displays_fast, enumerate_real_displays, read_memory_usage_gb,
    read_real_device_identity, set_external_ddc_brightness, CpuUsageTracker,
};
use super::windows::wmi::{
    read_asus_fan_rpms, read_internal_brightness, read_wmi_snapshot, set_internal_brightness,
};

/// Production Windows + NVIDIA NVML + Read-Only ASUS WMI hardware provider.
///
/// Only verified user-mode APIs are marked controllable; unsupported or unverified
/// firmware controls remain explicitly disabled rather than fabricated.
pub struct WindowsHardwareProvider {
    nvml: NvmlReader,
    cpu_tracker: CpuUsageTracker,
    pdh_sensors: Mutex<Option<PdhSensorReader>>,
    pawnio: Mutex<Option<PawnIoIntelMsr>>,
}

impl Default for WindowsHardwareProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl WindowsHardwareProvider {
    pub fn new() -> Self {
        Self {
            nvml: NvmlReader::new(),
            cpu_tracker: CpuUsageTracker::new(),
            pdh_sensors: Mutex::new(None),
            pawnio: Mutex::new(None),
        }
    }

    fn with_pawnio<T>(
        &self,
        f: impl FnOnce(&PawnIoIntelMsr) -> FurinaResult<T>,
    ) -> FurinaResult<T> {
        let mut guard = self.pawnio.lock().expect("pawnio lock");
        if guard.is_none() {
            *guard = Some(PawnIoIntelMsr::open()?);
        }
        let msr = guard.as_ref().expect("initialized pawnio");
        f(msr)
    }

    fn sample_pdh_sensors(&self) -> CpuKernelTelemetry {
        let mut guard = self.pdh_sensors.lock().expect("pdh sensors lock");
        if guard.is_none() {
            *guard = PdhSensorReader::open();
        }
        guard
            .as_ref()
            .map(PdhSensorReader::sample)
            .unwrap_or_default()
    }

    fn live_or_unavailable(
        value: Option<f32>,
        unit: &str,
        source: &str,
        unavailable_reason: &str,
    ) -> SensorReading {
        if value.is_some() {
            SensorReading {
                value,
                unit: unit.to_string(),
                source: source.to_string(),
                quality: SensorQuality::Live,
                reason: None,
            }
        } else {
            SensorReading {
                value: None,
                unit: unit.to_string(),
                source: source.to_string(),
                quality: SensorQuality::Unavailable,
                reason: Some(unavailable_reason.to_string()),
            }
        }
    }
}

impl CapabilityProvider for WindowsHardwareProvider {
    fn provider_name(&self) -> &'static str {
        "WindowsHardwareProvider"
    }

    fn discover_capabilities(&self) -> FurinaResult<DeviceCapabilities> {
        let now = Utc::now().to_rfc3339();
        let has_nvml = self.nvml.is_available();
        let has_internal_brightness = read_internal_brightness().is_some();
        let displays = enumerate_real_displays();
        let has_ddc = displays
            .iter()
            .any(|d| !d.is_internal && d.ddc_ci_supported);
        let (cpu_rpm, gpu_rpm) = read_asus_fan_rpms();
        let has_fans = cpu_rpm.is_some() || gpu_rpm.is_some();
        let pawnio_pl = self.with_pawnio(|p| p.read_power_limits_watts());
        let (pl_status, pl_ctrl, pl_src, pl_conf, pl_reason) = match pawnio_pl {
            Ok((pl1, pl2, false)) => (
                CapabilityStatus::Supported,
                true,
                "PawnIO IntelMSR (0x610)",
                CapabilityConfidence::Verified,
                format!("PawnIO IntelMSR active (current PL1 {pl1}W / PL2 {pl2}W)."),
            ),
            Ok((pl1, pl2, true)) => (
                CapabilityStatus::Unsupported,
                false,
                "PawnIO IntelMSR (0x610)",
                CapabilityConfidence::Unavailable,
                format!("MSR_PKG_POWER_LIMIT is locked by BIOS (PL1 {pl1}W / PL2 {pl2}W)."),
            ),
            Err(_) if is_pawnio_installed() => (
                CapabilityStatus::Unknown,
                false,
                "PawnIO IntelMSR",
                CapabilityConfidence::Unavailable,
                "PawnIO installed; click 'Relaunch as Admin (UAC)' in Settings to enable PL1/PL2 MSR writes.".to_string(),
            ),
            Err(_) => (
                CapabilityStatus::Unknown,
                false,
                "Platform / Firmware",
                CapabilityConfidence::Unavailable,
                "Install PawnIO to enable IntelMSR PL1/PL2 control.".to_string(),
            ),
        };

        let make = |id: &str,
                    label: &str,
                    category: &str,
                    status: CapabilityStatus,
                    controllable: bool,
                    source: &str,
                    confidence: CapabilityConfidence,
                    reason: &str| CapabilityEntry {
            id: id.to_string(),
            label: label.to_string(),
            category: category.to_string(),
            status,
            supported: status == CapabilityStatus::Supported,
            available: status != CapabilityStatus::Unsupported,
            controllable,
            source: source.to_string(),
            confidence,
            reason: reason.to_string(),
            last_checked_at: now.clone(),
        };

        Ok(DeviceCapabilities {
            mode_label: "LIVE (Windows + NVML + ASUS WMI Read-Only)".to_string(),
            is_mock: false,
            capabilities: vec![
                make(
                    "system.identity.read",
                    "System Identity & RAM Telemetry",
                    "System",
                    CapabilityStatus::Supported,
                    false,
                    "Windows Registry + GlobalMemoryStatusEx",
                    CapabilityConfidence::Verified,
                    "Verified live on ASUS Vivobook 16.",
                ),
                make(
                    "cpu.temperature.read",
                    "CPU Thermal Zone, Clock & RAPL Power",
                    "CPU",
                    CapabilityStatus::Supported,
                    false,
                    "Windows PDH (ACPI + IntelPPM + IntelPMT)",
                    CapabilityConfidence::Verified,
                    "Live thermal zone temperature, dynamic IntelPPM clock, and IntelPMT RAPL package power via existing signed Windows drivers.",
                ),
                make(
                    "cpu.power_policy.write",
                    "Windows Power Plan & Mode Overlay",
                    "Performance",
                    CapabilityStatus::Supported,
                    true,
                    "powrprof.dll (PowerSetActiveScheme / Overlay)",
                    CapabilityConfidence::Verified,
                    "Verified active Windows power scheme and Windows 11 power overlay switching.",
                ),
                make(
                    "cpu.power_limit.write",
                    "CPU PL1 / PL2 Watt Limits",
                    "Performance",
                    pl_status,
                    pl_ctrl,
                    pl_src,
                    pl_conf,
                    &pl_reason,
                ),
                make(
                    "gpu.telemetry.read",
                    "NVIDIA RTX 4050 Live Telemetry",
                    "GPU",
                    if has_nvml {
                        CapabilityStatus::Supported
                    } else {
                        CapabilityStatus::Error
                    },
                    false,
                    "NVIDIA NVML (nvml.dll)",
                    if has_nvml {
                        CapabilityConfidence::Verified
                    } else {
                        CapabilityConfidence::Unavailable
                    },
                    if has_nvml {
                        "Live GPU temperature, utilization, graphics clock, and power draw via nvml.dll."
                    } else {
                        "nvml.dll failed to initialize or GPU is in low-power D3 state."
                    },
                ),
                make(
                    "gpu.power_limit.write",
                    "GPU TGP / Power Target",
                    "GPU",
                    CapabilityStatus::Unsupported,
                    false,
                    "NVIDIA NVML",
                    CapabilityConfidence::Unavailable,
                    "RTX 4050 Laptop GPU reports power limit control as unsupported ([N/A]) via NVML.",
                ),
                make(
                    "fan.rpm.read",
                    "ASUS Fan Tachometer Telemetry",
                    "Cooling",
                    if has_fans {
                        CapabilityStatus::Supported
                    } else {
                        CapabilityStatus::Unknown
                    },
                    false,
                    "AsusAtkWmi_WMNB::DSTS (Read-Only)",
                    if has_fans {
                        CapabilityConfidence::Verified
                    } else {
                        CapabilityConfidence::Unavailable
                    },
                    if has_fans {
                        "Live CPU/GPU fan RPM read via AsusAtkWmi_WMNB::DSTS."
                    } else {
                        "ASUS WMI fan tachometer read did not return active RPM data."
                    },
                ),
                make(
                    "fan.profile.write",
                    "OEM Cooling Preset Write",
                    "Cooling",
                    CapabilityStatus::Unsupported,
                    false,
                    "AsusAtkWmi_WMNB",
                    CapabilityConfidence::Unavailable,
                    "DSTS(0x00120075) returned unsupported (0xFFFFFFFE) on V3607VU; manage OEM fan presets in MyASUS.",
                ),
                make(
                    "fan.curve.write",
                    "Manual Custom Fan Curve",
                    "Cooling",
                    CapabilityStatus::Unsupported,
                    false,
                    "Safety Policy",
                    CapabilityConfidence::Unavailable,
                    "Disabled: raw EC writes are prohibited and V3607VU exposes no verified fan curve API.",
                ),
                make(
                    "display.internal_brightness.write",
                    "Internal Panel Brightness",
                    "Display",
                    if has_internal_brightness {
                        CapabilityStatus::Supported
                    } else {
                        CapabilityStatus::Unsupported
                    },
                    has_internal_brightness,
                    "WMI WmiMonitorBrightnessMethods",
                    if has_internal_brightness {
                        CapabilityConfidence::Verified
                    } else {
                        CapabilityConfidence::Unavailable
                    },
                    if has_internal_brightness {
                        "Real internal panel brightness read and WmiSetBrightness write verified."
                    } else {
                        "WmiMonitorBrightnessMethods not exposed on current display session."
                    },
                ),
                make(
                    "display.external_brightness.write",
                    "External Monitor DDC/CI Brightness",
                    "Display",
                    if has_ddc {
                        CapabilityStatus::Supported
                    } else {
                        CapabilityStatus::Unsupported
                    },
                    has_ddc,
                    "Win32 dxva2.dll (DDC/CI)",
                    if has_ddc {
                        CapabilityConfidence::Verified
                    } else {
                        CapabilityConfidence::Unavailable
                    },
                    if has_ddc {
                        "External DDC/CI monitor brightness verified."
                    } else {
                        "No DDC/CI-capable external monitor currently attached."
                    },
                ),
                make(
                    "battery.telemetry.read",
                    "Battery Charge, Health & Rate Telemetry",
                    "Battery",
                    CapabilityStatus::Supported,
                    false,
                    "GetSystemPowerStatus + root\\wmi BatteryStatus",
                    CapabilityConfidence::Verified,
                    "Live charge %, capacity health, and charge/discharge watts verified.",
                ),
                make(
                    "battery.charge_limit.write",
                    "Battery Charge Threshold (60/80/100%)",
                    "Battery",
                    CapabilityStatus::Unknown,
                    false,
                    "AsusAtkWmi_WMNB",
                    CapabilityConfidence::Unavailable,
                    "ASUS Battery Care threshold WMI ID not verified writable on V3607VU; use MyASUS.",
                ),
            ],
        })
    }
}

impl DeviceInfoProvider for WindowsHardwareProvider {
    fn read_device_identity(&self) -> FurinaResult<DeviceIdentity> {
        Ok(read_real_device_identity())
    }
}

impl DisplayProvider for WindowsHardwareProvider {
    fn enumerate_displays(&self) -> FurinaResult<Vec<DisplayInfo>> {
        Ok(enumerate_real_displays())
    }

    fn set_brightness(&self, display_id: &str, value: u8) -> FurinaResult<ApplyReport> {
        if display_id == "internal-panel-1" {
            let applied = set_internal_brightness(value)?;
            Ok(ApplyReport {
                action: "set_display_brightness".to_string(),
                requested_value: format!("{value}%"),
                applied_value: Some(format!("{applied}%")),
                status: ApplyStatus::Success,
                provider: "WmiMonitorBrightnessMethods".to_string(),
                timestamp: Utc::now().to_rfc3339(),
                message: format!("Internal display brightness set to {applied}%."),
                warnings: vec![],
            })
        } else {
            let applied = set_external_ddc_brightness(display_id, value)?;
            Ok(ApplyReport {
                action: "set_display_brightness".to_string(),
                requested_value: format!("{value}%"),
                applied_value: Some(format!("{applied}%")),
                status: ApplyStatus::Success,
                provider: "WindowsDDC (dxva2.dll)".to_string(),
                timestamp: Utc::now().to_rfc3339(),
                message: format!("External monitor brightness set to {applied}% via DDC/CI."),
                warnings: vec![],
            })
        }
    }
}

impl BatteryProvider for WindowsHardwareProvider {
    fn read_battery(&self) -> FurinaResult<BatteryInfo> {
        Ok(read_real_battery())
    }
}

impl TelemetryProvider for WindowsHardwareProvider {
    fn read_snapshot(&self) -> FurinaResult<TelemetrySnapshot> {
        let cpu_usage = self.cpu_tracker.sample_percent();
        let cpu_kernel = self.sample_pdh_sensors();
        let pawnio_temp = self
            .with_pawnio(|p| Ok(p.read_package_temp_c()))
            .ok()
            .flatten();
        let (cpu_temp_val, cpu_temp_src) = if let Some(t) = pawnio_temp {
            (Some(t), "PawnIO IntelMSR (0x1B1)")
        } else {
            (cpu_kernel.cpu_temp_c, "ACPI Thermal Zone (PDH)")
        };
        let (mem_used, mem_total) = read_memory_usage_gb();
        let nvml = self.nvml.read_telemetry();
        let wmi = read_wmi_snapshot();
        let (cpu_rpm, gpu_rpm) = wmi.fan_rpms;
        let battery = read_real_battery_with_wmi(&wmi.battery);
        let displays = enumerate_displays_fast(wmi.internal_brightness.as_ref());

        let gpu_power = nvml.as_ref().and_then(|g| g.power_watts);
        let cpu_power = cpu_kernel.cpu_power_watts;
        let battery_discharge = battery
            .charge_rate_watts
            .filter(|&w| w < 0.0)
            .map(|w| -w)
            .unwrap_or(0.0);

        let estimated_load = if battery_discharge > 0.0 {
            battery_discharge
        } else {
            cpu_power.unwrap_or(0.0) + gpu_power.unwrap_or(0.0)
        };

        Ok(TelemetrySnapshot {
            captured_at: Utc::now().to_rfc3339(),
            is_mock: false,
            power_source: battery.power_source,
            cpu_temp_c: Self::live_or_unavailable(
                cpu_temp_val,
                "°C",
                cpu_temp_src,
                "Thermal Zone counter unavailable.",
            ),
            cpu_usage_percent: Self::live_or_unavailable(
                cpu_usage,
                "%",
                "Win32 GetSystemTimes",
                "CPU usage sample initializing.",
            ),
            cpu_clock_mhz: Self::live_or_unavailable(
                cpu_kernel.cpu_clock_mhz,
                "MHz",
                "IntelPPM (PDH)",
                "Processor Performance counter initializing.",
            ),
            cpu_power_watts: Self::live_or_unavailable(
                cpu_power,
                "W",
                "IntelPMT RAPL (PDH)",
                "Energy Meter RAPL counter initializing.",
            ),
            gpu_temp_c: Self::live_or_unavailable(
                nvml.as_ref().and_then(|g| g.temp_c),
                "°C",
                "NVIDIA NVML",
                "NVML unavailable or dGPU sleeping.",
            ),
            gpu_usage_percent: Self::live_or_unavailable(
                nvml.as_ref().and_then(|g| g.usage_percent),
                "%",
                "NVIDIA NVML",
                "NVML unavailable or dGPU sleeping.",
            ),
            gpu_clock_mhz: Self::live_or_unavailable(
                nvml.as_ref().and_then(|g| g.clock_mhz),
                "MHz",
                "NVIDIA NVML",
                "NVML unavailable or dGPU sleeping.",
            ),
            gpu_power_watts: Self::live_or_unavailable(
                gpu_power,
                "W",
                "NVIDIA NVML",
                "NVML unavailable or dGPU sleeping.",
            ),
            memory_used_gb: Self::live_or_unavailable(
                mem_used,
                "GB",
                "Win32 GlobalMemoryStatusEx",
                "Memory counter unavailable.",
            ),
            memory_total_gb: mem_total,
            fan_cpu_rpm: Self::live_or_unavailable(
                cpu_rpm,
                "RPM",
                "AsusAtkWmi_WMNB::DSTS",
                "CPU fan sensor unavailable.",
            ),
            fan_gpu_rpm: Self::live_or_unavailable(
                gpu_rpm,
                "RPM",
                "AsusAtkWmi_WMNB::DSTS",
                "GPU fan sensor unavailable.",
            ),
            active_cooling_mode: CoolingMode::OemAuto,
            cooling_control_owner: "ASUS Firmware / MyASUS (OEM Auto)".to_string(),
            battery,
            displays,
            adapter_rated_watts: None,
            estimated_system_load_watts: (estimated_load * 10.0).round() / 10.0,
        })
    }

    fn set_simulated_power_source(&self, _source: PowerSource) -> FurinaResult<()> {
        Err(FurinaError::CapabilityBlocked {
            capability: "telemetry.power_source.simulate".to_string(),
            reason:
                "Running with live hardware telemetry; AC/Battery follows physical power state."
                    .to_string(),
        })
    }
}

impl ProfileControlProvider for WindowsHardwareProvider {
    fn apply_policy(&self, profile_name: &str, policy: &PolicyBundle) -> FurinaResult<ApplyReport> {
        let mut applied_plan = apply_windows_cpu_policy(&policy.cpu)?;
        let mut warnings = Vec::new();

        if let Some(pl1) = policy.cpu.soft_power_limit_watts {
            let pl2 = pl1.saturating_add(15).min(115);
            match self.with_pawnio(|p| p.set_package_power_limits_watts(pl1, pl2)) {
                Ok(()) => {
                    applied_plan.push_str(&format!(", PL1 {pl1}W / PL2 {pl2}W"));
                }
                Err(err) => {
                    warnings.push(format!("PL1/PL2 MSR skipped: {err}"));
                }
            }
        }

        if let Err(err) = set_internal_brightness(policy.display.internal_brightness_percent) {
            if read_internal_brightness().is_some() {
                return Err(FurinaError::Provider {
                    provider: "WmiMonitorBrightnessMethods".to_string(),
                    message: format!("Failed to apply profile display brightness: {err}"),
                });
            }
            warnings.push(format!("Display brightness skipped: {err}"));
        }

        if policy.cooling.mode != CoolingMode::OemAuto {
            warnings.push(
                "OEM fan preset write is unverified on V3607VU; ASUS firmware keeps automatic fan control."
                    .to_string(),
            );
        }

        Ok(ApplyReport {
            action: "activate_profile".to_string(),
            requested_value: profile_name.to_string(),
            applied_value: Some(format!(
                "{profile_name} ({applied_plan}, {}% brightness)",
                policy.display.internal_brightness_percent
            )),
            status: if warnings.is_empty() {
                ApplyStatus::Success
            } else {
                ApplyStatus::Partial
            },
            provider: "WindowsPower + WmiMonitorBrightnessMethods".to_string(),
            timestamp: Utc::now().to_rfc3339(),
            message: format!(
                "Applied '{profile_name}' ({applied_plan}, brightness {}%).",
                policy.display.internal_brightness_percent
            ),
            warnings,
        })
    }

    fn set_cooling_mode(&self, _mode: CoolingMode) -> FurinaResult<ApplyReport> {
        Err(FurinaError::CapabilityBlocked {
            capability: "fan.profile.write".to_string(),
            reason:
                "ASUS WMI fan preset write is unsupported on V3607VU; manage presets via MyASUS."
                    .to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_real_device_identity_and_capabilities_safely() {
        let provider = WindowsHardwareProvider::new();
        let identity = provider.read_device_identity().expect("device identity");
        assert!(!identity.is_mock);
        assert!(!identity.model.is_empty());

        let caps = provider.discover_capabilities().expect("capabilities");
        assert!(!caps.is_mock);
        assert!(caps.find("cpu.power_policy.write").is_some());
        assert_eq!(
            caps.find("fan.curve.write").map(|c| c.controllable),
            Some(false)
        );
    }
}
