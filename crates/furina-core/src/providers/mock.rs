use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use chrono::Utc;

use crate::domain::capability::{
    CapabilityConfidence, CapabilityEntry, CapabilityStatus, DeviceCapabilities,
};
use crate::domain::device::{BatteryInfo, DeviceIdentity, DisplayInfo, PowerSource};
use crate::domain::profile::{
    ApplyReport, ApplyStatus, CoolingMode, CpuPowerPreference, GpuPolicyMode, PolicyBundle,
};
use crate::domain::telemetry::{SensorQuality, SensorReading, TelemetrySnapshot};
use crate::error::{FurinaError, FurinaResult};

use super::traits::{
    BatteryProvider, CapabilityProvider, DeviceInfoProvider, DisplayProvider,
    ProfileControlProvider, TelemetryProvider,
};

#[derive(Debug)]
struct MockState {
    power_source: PowerSource,
    cooling_mode: CoolingMode,
    cpu_preference: CpuPowerPreference,
    gpu_mode: GpuPolicyMode,
    internal_brightness: u8,
    external_brightness: u8,
    battery_saver: bool,
    charge_limit: u8,
    battery_percent: u8,
    fail_next_policy_apply: bool,
}

impl Default for MockState {
    fn default() -> Self {
        Self {
            power_source: PowerSource::Ac,
            cooling_mode: CoolingMode::Standard,
            cpu_preference: CpuPowerPreference::Balanced,
            gpu_mode: GpuPolicyMode::Standard,
            internal_brightness: 70,
            external_brightness: 65,
            battery_saver: false,
            charge_limit: 80,
            battery_percent: 84,
            fail_next_policy_apply: false,
        }
    }
}

/// Deterministic mock hardware provider for Phase 1 & Phase 2 UI/core development.
///
/// Clearly labels all readings and capabilities as `mock` / `DEMO` so the UI
/// never presents simulated numbers as real ASUS V16 sensor telemetry.
#[derive(Debug)]
pub struct MockHardwareProvider {
    state: Mutex<MockState>,
    tick_counter: AtomicU64,
}

impl Default for MockHardwareProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl MockHardwareProvider {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(MockState::default()),
            tick_counter: AtomicU64::new(0),
        }
    }

    /// Test helper to verify rollback behavior when a provider write fails.
    pub fn set_fail_next_policy_apply(&self, should_fail: bool) {
        if let Ok(mut guard) = self.state.lock() {
            guard.fail_next_policy_apply = should_fail;
        }
    }

    fn mock_reading(value: Option<f32>, unit: &str, reason: Option<&str>) -> SensorReading {
        SensorReading {
            value,
            unit: unit.to_string(),
            source: "MockHardwareProvider (DEMO)".to_string(),
            quality: if value.is_some() {
                SensorQuality::Mock
            } else {
                SensorQuality::Unavailable
            },
            reason: reason.map(ToString::to_string),
        }
    }
}

impl CapabilityProvider for MockHardwareProvider {
    fn provider_name(&self) -> &'static str {
        "MockHardwareProvider"
    }

    fn discover_capabilities(&self) -> FurinaResult<DeviceCapabilities> {
        let now = Utc::now().to_rfc3339();
        let make = |id: &str,
                    label: &str,
                    category: &str,
                    status: CapabilityStatus,
                    controllable: bool,
                    reason: &str| CapabilityEntry {
            id: id.to_string(),
            label: label.to_string(),
            category: category.to_string(),
            status,
            supported: status == CapabilityStatus::Supported || status == CapabilityStatus::Mock,
            available: status != CapabilityStatus::Unsupported,
            controllable,
            source: "MockHardwareProvider (Phase 1-2)".to_string(),
            confidence: if status == CapabilityStatus::Mock {
                CapabilityConfidence::BestEffort
            } else {
                CapabilityConfidence::Unavailable
            },
            reason: reason.to_string(),
            last_checked_at: now.clone(),
        };

        Ok(DeviceCapabilities {
            mode_label: "DEMO (Mock Provider)".to_string(),
            is_mock: true,
            capabilities: vec![
                make(
                    "cpu.temperature.read",
                    "CPU Temperature Telemetry",
                    "CPU",
                    CapabilityStatus::Mock,
                    false,
                    "Simulated in DEMO mode; real V3607VU sensor probing starts in Phase 3.",
                ),
                make(
                    "cpu.power_policy.write",
                    "CPU Windows Power Mode / EPP",
                    "Performance",
                    CapabilityStatus::Mock,
                    true,
                    "Simulated profile policy target in DEMO mode.",
                ),
                make(
                    "cpu.power_limit.write",
                    "CPU PL1 / PL2 Watt Limits",
                    "Performance",
                    CapabilityStatus::Unknown,
                    false,
                    "Unverified on ASUS Vivobook 16 V3607VU; locked until a verified safe API is confirmed.",
                ),
                make(
                    "gpu.temperature.read",
                    "NVIDIA RTX 4050 Telemetry",
                    "GPU",
                    CapabilityStatus::Mock,
                    false,
                    "Simulated in DEMO mode; NVML probe scheduled for Phase 3.",
                ),
                make(
                    "gpu.power_limit.write",
                    "GPU TGP / Power Target",
                    "GPU",
                    CapabilityStatus::Unknown,
                    false,
                    "Unverified on RTX 4050 Laptop GPU; disabled to protect OEM limits.",
                ),
                make(
                    "fan.profile.write",
                    "OEM Cooling Preset",
                    "Cooling",
                    CapabilityStatus::Mock,
                    true,
                    "Simulated Silent/Standard/Performance presets in DEMO mode; real ASUS WMI probing in Phase 4.",
                ),
                make(
                    "fan.rpm.read",
                    "Fan RPM Telemetry",
                    "Cooling",
                    CapabilityStatus::Mock,
                    false,
                    "Simulated in DEMO mode; real fan tachometers require ASUS WMI verification.",
                ),
                make(
                    "fan.curve.write",
                    "Manual Custom Fan Curve",
                    "Cooling",
                    CapabilityStatus::Unsupported,
                    false,
                    "Disabled by safety policy: no verified V3607VU fan curve interface; raw EC writes prohibited.",
                ),
                make(
                    "display.internal_brightness.write",
                    "Internal Panel Brightness",
                    "Display",
                    CapabilityStatus::Mock,
                    true,
                    "Simulated in DEMO mode; WmiSetBrightness verification scheduled for Phase 4.",
                ),
                make(
                    "display.external_brightness.write",
                    "External Monitor DDC/CI Brightness",
                    "Display",
                    CapabilityStatus::Unknown,
                    false,
                    "External DDC/CI path has not been probed yet.",
                ),
                make(
                    "battery.charge_limit.write",
                    "Battery Charge Threshold (60/80/100%)",
                    "Battery",
                    CapabilityStatus::Unknown,
                    false,
                    "ASUS Battery Care threshold interface unverified on V3607VU; use MyASUS until Phase 4 verification.",
                ),
            ],
        })
    }
}

impl DeviceInfoProvider for MockHardwareProvider {
    fn read_device_identity(&self) -> FurinaResult<DeviceIdentity> {
        Ok(DeviceIdentity {
            manufacturer: "ASUSTeK COMPUTER INC.".to_string(),
            model: "ASUS Vivobook 16 V3607VU_V3607VU".to_string(),
            sku: "V3607VU (DEMO Profile)".to_string(),
            bios_version: "V3607VU.305".to_string(),
            cpu_name: "Intel(R) Core(TM) 5 210H".to_string(),
            cpu_cores: 8,
            cpu_threads: 12,
            gpu_primary: "NVIDIA GeForce RTX 4050 Laptop GPU".to_string(),
            gpu_integrated: "Intel(R) Graphics".to_string(),
            memory_total_gb: 16.0,
            os_version: "Windows 11 Home Single Language (Build 26300)".to_string(),
            adapter_rated_watts: None,
            is_mock: true,
        })
    }
}

impl DisplayProvider for MockHardwareProvider {
    fn enumerate_displays(&self) -> FurinaResult<Vec<DisplayInfo>> {
        let guard = self
            .state
            .lock()
            .map_err(|_| FurinaError::Internal("Mock state lock poisoned".to_string()))?;
        Ok(vec![
            DisplayInfo {
                id: "internal-panel-1".to_string(),
                name: "Built-in Laptop Panel (DEMO)".to_string(),
                is_internal: true,
                resolution: "1920 x 1200".to_string(),
                refresh_rate_hz: 144,
                hdr_supported: false,
                ddc_ci_supported: false,
                brightness_controllable: true,
                brightness_percent: Some(guard.internal_brightness),
                manufacturer_code: "CSW164D".to_string(),
                connection_type: "Internal eDP".to_string(),
                status_label: "DEMO".to_string(),
            },
            DisplayInfo {
                id: "external-hdmi-demo".to_string(),
                name: "External Monitor (Not Verified)".to_string(),
                is_internal: false,
                resolution: "2560 x 1440".to_string(),
                refresh_rate_hz: 60,
                hdr_supported: true,
                ddc_ci_supported: false,
                brightness_controllable: false,
                brightness_percent: Some(guard.external_brightness),
                manufacturer_code: "UNKNOWN".to_string(),
                connection_type: "HDMI / DDC-CI Unverified".to_string(),
                status_label: "UNKNOWN".to_string(),
            },
        ])
    }

    fn set_brightness(&self, display_id: &str, value: u8) -> FurinaResult<ApplyReport> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| FurinaError::Internal("Mock state lock poisoned".to_string()))?;

        match display_id {
            "internal-panel-1" => {
                guard.internal_brightness = value;
                Ok(ApplyReport {
                    action: "set_display_brightness".to_string(),
                    requested_value: format!("{value}%"),
                    applied_value: Some(format!("{value}%")),
                    status: ApplyStatus::Success,
                    provider: "MockHardwareProvider".to_string(),
                    timestamp: Utc::now().to_rfc3339(),
                    message: format!("Simulated internal panel brightness updated to {value}%."),
                    warnings: vec![
                        "DEMO mode: physical panel brightness was not modified.".to_string()
                    ],
                })
            }
            _ => Err(FurinaError::CapabilityBlocked {
                capability: "display.external_brightness.write".to_string(),
                reason: "DDC/CI brightness is not verified for this display path.".to_string(),
            }),
        }
    }
}

impl BatteryProvider for MockHardwareProvider {
    fn read_battery(&self) -> FurinaResult<BatteryInfo> {
        let guard = self
            .state
            .lock()
            .map_err(|_| FurinaError::Internal("Mock state lock poisoned".to_string()))?;

        let charging_state = match guard.power_source {
            PowerSource::Ac => {
                if guard.battery_percent >= guard.charge_limit {
                    "AC Connected (At Threshold)"
                } else {
                    "Charging (AC)"
                }
            }
            PowerSource::Battery => "Discharging (Battery)",
            PowerSource::Unknown => "Unknown",
        };

        Ok(BatteryInfo {
            charge_percent: guard.battery_percent,
            charging_state: charging_state.to_string(),
            power_source: guard.power_source,
            design_capacity_mwh: Some(63_000),
            full_charge_capacity_mwh: Some(60_480),
            health_percent: Some(96),
            charge_rate_watts: Some(match guard.power_source {
                PowerSource::Ac => 12.4,
                PowerSource::Battery => -18.5,
                PowerSource::Unknown => 0.0,
            }),
            estimated_minutes_remaining: match guard.power_source {
                PowerSource::Battery => Some(215),
                _ => None,
            },
            charge_limit_percent: Some(guard.charge_limit),
            charge_limit_supported: false,
            status_label: "DEMO".to_string(),
        })
    }
}

impl TelemetryProvider for MockHardwareProvider {
    fn read_snapshot(&self) -> FurinaResult<TelemetrySnapshot> {
        let tick = self.tick_counter.fetch_add(1, Ordering::Relaxed);
        let wave = ((tick % 8) as f32 - 3.5) * 0.9;

        let (power_source, cooling_mode, cpu_pref, gpu_mode, internal_brightness) = {
            let guard = self
                .state
                .lock()
                .map_err(|_| FurinaError::Internal("Mock state lock poisoned".to_string()))?;
            (
                guard.power_source,
                guard.cooling_mode,
                guard.cpu_preference,
                guard.gpu_mode,
                guard.internal_brightness,
            )
        };

        let (base_cpu_temp, base_cpu_load, base_cpu_watts, base_cpu_clock) = match cpu_pref {
            CpuPowerPreference::PowerSaver => (47.0, 14.0, 11.5, 1950.0),
            CpuPowerPreference::Balanced => (58.0, 29.0, 24.0, 3250.0),
            CpuPowerPreference::Performance => (71.0, 56.0, 46.5, 4350.0),
        };

        let (base_gpu_temp, base_gpu_load, base_gpu_watts, base_gpu_clock) = match gpu_mode {
            GpuPolicyMode::Eco => (43.0, 4.0, 6.0, 620.0),
            GpuPolicyMode::Standard => (53.0, 24.0, 26.0, 1590.0),
            GpuPolicyMode::Performance => (64.0, 62.0, 52.0, 2190.0),
        };

        let (cpu_rpm, gpu_rpm) = match cooling_mode {
            CoolingMode::Silent => (1850.0, 1700.0),
            CoolingMode::Standard | CoolingMode::OemAuto => (2650.0, 2500.0),
            CoolingMode::Performance => (3800.0, 3650.0),
        };

        let cpu_watts = (base_cpu_watts + wave * 0.6).max(5.0);
        let gpu_watts = (base_gpu_watts + wave * 0.8).max(3.0);
        let display_and_other = 8.0 + (internal_brightness as f32 / 100.0) * 4.5;
        let battery = self.read_battery()?;
        let displays = self.enumerate_displays()?;

        Ok(TelemetrySnapshot {
            captured_at: Utc::now().to_rfc3339(),
            is_mock: true,
            power_source,
            cpu_temp_c: Self::mock_reading(Some((base_cpu_temp + wave).round()), "°C", None),
            cpu_usage_percent: Self::mock_reading(
                Some((base_cpu_load + wave * 2.1).clamp(2.0, 99.0).round()),
                "%",
                None,
            ),
            cpu_clock_mhz: Self::mock_reading(
                Some((base_cpu_clock + wave * 45.0).round()),
                "MHz",
                None,
            ),
            cpu_power_watts: Self::mock_reading(Some((cpu_watts * 10.0).round() / 10.0), "W", None),
            gpu_temp_c: Self::mock_reading(Some((base_gpu_temp + wave * 0.7).round()), "°C", None),
            gpu_usage_percent: Self::mock_reading(
                Some((base_gpu_load + wave * 2.5).clamp(1.0, 99.0).round()),
                "%",
                None,
            ),
            gpu_clock_mhz: Self::mock_reading(
                Some((base_gpu_clock + wave * 30.0).round()),
                "MHz",
                None,
            ),
            gpu_power_watts: Self::mock_reading(Some((gpu_watts * 10.0).round() / 10.0), "W", None),
            memory_used_gb: Self::mock_reading(Some(7.8), "GB", None),
            memory_total_gb: 16.0,
            fan_cpu_rpm: Self::mock_reading(Some((cpu_rpm + wave * 25.0).round()), "RPM", None),
            fan_gpu_rpm: Self::mock_reading(Some((gpu_rpm + wave * 25.0).round()), "RPM", None),
            active_cooling_mode: cooling_mode,
            cooling_control_owner: "DEMO (Simulated OEM Auto)".to_string(),
            battery,
            displays,
            adapter_rated_watts: None,
            estimated_system_load_watts: ((cpu_watts + gpu_watts + display_and_other) * 10.0)
                .round()
                / 10.0,
        })
    }

    fn set_simulated_power_source(&self, source: PowerSource) -> FurinaResult<()> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| FurinaError::Internal("Mock state lock poisoned".to_string()))?;
        guard.power_source = source;
        Ok(())
    }
}

impl ProfileControlProvider for MockHardwareProvider {
    fn apply_policy(&self, profile_name: &str, policy: &PolicyBundle) -> FurinaResult<ApplyReport> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| FurinaError::Internal("Mock state lock poisoned".to_string()))?;

        if guard.fail_next_policy_apply {
            guard.fail_next_policy_apply = false;
            return Err(FurinaError::Provider {
                provider: "MockHardwareProvider".to_string(),
                message: "Simulated hardware provider failure during policy apply.".to_string(),
            });
        }

        guard.cpu_preference = policy.cpu.preference;
        guard.gpu_mode = policy.gpu.mode;
        guard.cooling_mode = policy.cooling.mode;
        guard.internal_brightness = policy.display.internal_brightness_percent;
        guard.battery_saver = policy.battery.battery_saver_enabled;

        let mut warnings = vec![
            "DEMO mode active: changes apply to simulated state only until ASUS V16 providers are verified."
                .to_string(),
        ];
        if policy.battery.charge_limit_percent.is_some() {
            warnings.push(
                "Battery charge threshold write is unverified on V3607VU and was not sent to firmware."
                    .to_string(),
            );
        }

        Ok(ApplyReport {
            action: "activate_profile".to_string(),
            requested_value: profile_name.to_string(),
            applied_value: Some(profile_name.to_string()),
            status: ApplyStatus::Success,
            provider: "MockHardwareProvider".to_string(),
            timestamp: Utc::now().to_rfc3339(),
            message: format!("Profile '{profile_name}' applied to DEMO hardware state."),
            warnings,
        })
    }

    fn set_cooling_mode(&self, mode: CoolingMode) -> FurinaResult<ApplyReport> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| FurinaError::Internal("Mock state lock poisoned".to_string()))?;
        guard.cooling_mode = mode;
        Ok(ApplyReport {
            action: "set_cooling_mode".to_string(),
            requested_value: format!("{mode:?}"),
            applied_value: Some(format!("{mode:?}")),
            status: ApplyStatus::Success,
            provider: "MockHardwareProvider".to_string(),
            timestamp: Utc::now().to_rfc3339(),
            message: format!("Simulated cooling preset changed to {mode:?}."),
            warnings: vec!["DEMO mode: real ASUS fan preset was not modified.".to_string()],
        })
    }
}
