use serde::{Deserialize, Serialize};

/// Current power delivery source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PowerSource {
    Ac,
    Battery,
    Unknown,
}

/// Static / discovered system identity.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceIdentity {
    pub manufacturer: String,
    pub model: String,
    pub sku: String,
    pub bios_version: String,
    pub cpu_name: String,
    pub cpu_cores: u32,
    pub cpu_threads: u32,
    pub gpu_primary: String,
    pub gpu_integrated: String,
    pub memory_total_gb: f32,
    pub os_version: String,
    pub adapter_rated_watts: Option<u32>,
    pub is_mock: bool,
}

/// Display path & brightness capabilities.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayInfo {
    pub id: String,
    pub name: String,
    pub is_internal: bool,
    pub resolution: String,
    pub refresh_rate_hz: u32,
    pub hdr_supported: bool,
    pub ddc_ci_supported: bool,
    pub brightness_controllable: bool,
    pub brightness_percent: Option<u8>,
    pub manufacturer_code: String,
    pub connection_type: String,
    pub status_label: String,
}

/// Battery health and runtime state.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatteryInfo {
    pub charge_percent: u8,
    pub charging_state: String,
    pub power_source: PowerSource,
    pub design_capacity_mwh: Option<u32>,
    pub full_charge_capacity_mwh: Option<u32>,
    pub health_percent: Option<u8>,
    pub charge_rate_watts: Option<f32>,
    pub estimated_minutes_remaining: Option<u32>,
    pub charge_limit_percent: Option<u8>,
    pub charge_limit_supported: bool,
    pub status_label: String,
}
