use serde::{Deserialize, Serialize};

use super::device::{BatteryInfo, DisplayInfo, PowerSource};
use super::profile::CoolingMode;

/// Freshness / provenance quality of a telemetry value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SensorQuality {
    Live,
    Mock,
    Stale,
    Unavailable,
}

/// Single sensor reading with provenance metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SensorReading {
    pub value: Option<f32>,
    pub unit: String,
    pub source: String,
    pub quality: SensorQuality,
    pub reason: Option<String>,
}

/// Complete live telemetry snapshot sent to UI and Quick Panel.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TelemetrySnapshot {
    pub captured_at: String,
    pub is_mock: bool,
    pub power_source: PowerSource,
    pub cpu_temp_c: SensorReading,
    pub cpu_usage_percent: SensorReading,
    pub cpu_clock_mhz: SensorReading,
    pub cpu_power_watts: SensorReading,
    pub gpu_temp_c: SensorReading,
    pub gpu_usage_percent: SensorReading,
    pub gpu_clock_mhz: SensorReading,
    pub gpu_power_watts: SensorReading,
    pub memory_used_gb: SensorReading,
    pub memory_total_gb: f32,
    pub fan_cpu_rpm: SensorReading,
    pub fan_gpu_rpm: SensorReading,
    pub active_cooling_mode: CoolingMode,
    pub cooling_control_owner: String,
    pub battery: BatteryInfo,
    pub displays: Vec<DisplayInfo>,
    pub adapter_rated_watts: Option<u32>,
    pub estimated_system_load_watts: f32,
}

/// Compact point stored in bounded history for Overview charts.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TelemetryHistoryPoint {
    pub timestamp: String,
    pub cpu_temp_c: f32,
    pub gpu_temp_c: f32,
    pub cpu_power_watts: f32,
    pub gpu_power_watts: f32,
    pub cpu_usage_percent: f32,
    pub gpu_usage_percent: f32,
}
