use crate::domain::capability::DeviceCapabilities;
use crate::domain::device::{BatteryInfo, DeviceIdentity, DisplayInfo, PowerSource};
use crate::domain::profile::{ApplyReport, CoolingMode, PolicyBundle};
use crate::domain::telemetry::TelemetrySnapshot;
use crate::error::FurinaResult;

/// Discovers supported, unsupported, unknown, or mock hardware capabilities.
pub trait CapabilityProvider: Send + Sync {
    fn provider_name(&self) -> &'static str;
    fn discover_capabilities(&self) -> FurinaResult<DeviceCapabilities>;
}

/// Provides device identity and static system metadata.
pub trait DeviceInfoProvider: Send + Sync {
    fn read_device_identity(&self) -> FurinaResult<DeviceIdentity>;
}

/// Provides live or mock telemetry snapshots.
pub trait TelemetryProvider: Send + Sync {
    fn read_snapshot(&self) -> FurinaResult<TelemetrySnapshot>;
    fn set_simulated_power_source(&self, source: PowerSource) -> FurinaResult<()>;
}

/// Applies validated power, cooling, and battery policies.
pub trait ProfileControlProvider: Send + Sync {
    fn apply_policy(&self, profile_name: &str, policy: &PolicyBundle) -> FurinaResult<ApplyReport>;
    fn set_cooling_mode(&self, mode: CoolingMode) -> FurinaResult<ApplyReport>;
}

/// Enumerates displays and applies validated brightness changes.
pub trait DisplayProvider: Send + Sync {
    fn enumerate_displays(&self) -> FurinaResult<Vec<DisplayInfo>>;
    fn set_brightness(&self, display_id: &str, value: u8) -> FurinaResult<ApplyReport>;
}

/// Provides battery telemetry and supported threshold queries.
pub trait BatteryProvider: Send + Sync {
    fn read_battery(&self) -> FurinaResult<BatteryInfo>;
}
