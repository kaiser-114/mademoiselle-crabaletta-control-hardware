use serde::{Deserialize, Serialize};

/// Built-in profile classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuiltInProfileKind {
    PowerSaver,
    Balanced,
    Performance,
    Custom,
}

/// Windows/CPU performance policy preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CpuPowerPreference {
    PowerSaver,
    Balanced,
    Performance,
}

/// GPU runtime policy preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuPolicyMode {
    Eco,
    Standard,
    Performance,
}

/// OEM cooling preset request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoolingMode {
    Silent,
    Standard,
    Performance,
    OemAuto,
}

/// CPU policy configuration per power source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CpuPolicy {
    pub preference: CpuPowerPreference,
    pub max_processor_percent: u8,
    pub boost_enabled: bool,
    pub soft_power_limit_watts: Option<u16>,
}

/// GPU policy configuration per power source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuPolicy {
    pub mode: GpuPolicyMode,
    pub soft_power_limit_watts: Option<u16>,
}

/// Cooling policy configuration per power source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoolingPolicy {
    pub mode: CoolingMode,
    pub custom_curve_enabled: bool,
}

/// Display policy configuration per power source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayPolicy {
    pub internal_brightness_percent: u8,
    pub link_external_brightness: bool,
    pub target_refresh_hz: Option<u32>,
}

/// Battery policy configuration per power source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatteryPolicy {
    pub battery_saver_enabled: bool,
    pub charge_limit_percent: Option<u8>,
}

/// Soft thermal policy configuration per power source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThermalPolicy {
    pub soft_temp_target_c: u8,
    pub reduce_power_near_target: bool,
}

/// Complete policy set for one power source (AC or Battery).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PolicyBundle {
    pub cpu: CpuPolicy,
    pub gpu: GpuPolicy,
    pub cooling: CoolingPolicy,
    pub display: DisplayPolicy,
    pub battery: BatteryPolicy,
    pub thermal: ThermalPolicy,
}

/// Automation conditions stored with a profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AutomationRules {
    pub auto_on_ac: bool,
    pub auto_on_battery: bool,
}

/// Complete profile entity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub description: String,
    pub accent_color: String,
    pub icon: String,
    pub is_builtin: bool,
    pub builtin_kind: Option<BuiltInProfileKind>,
    pub is_favorite: bool,
    pub ac_policy: PolicyBundle,
    pub battery_policy: PolicyBundle,
    pub automation_rules: AutomationRules,
    pub created_at: String,
    pub updated_at: String,
}

/// Input payload for creating or updating a profile.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileInput {
    pub name: String,
    pub description: String,
    pub accent_color: String,
    pub icon: String,
    pub is_favorite: bool,
    pub ac_policy: PolicyBundle,
    pub battery_policy: PolicyBundle,
    pub automation_rules: AutomationRules,
}

/// Outcome status of applying a hardware/profile operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApplyStatus {
    Success,
    Partial,
    Unsupported,
    FailedRolledBack,
    Failed,
}

/// Structured report returned after applying a profile or control change.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyReport {
    pub action: String,
    pub requested_value: String,
    pub applied_value: Option<String>,
    pub status: ApplyStatus,
    pub provider: String,
    pub timestamp: String,
    pub message: String,
    pub warnings: Vec<String>,
}

/// Stored audit entry in `action_history`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionHistoryEntry {
    pub id: i64,
    pub timestamp: String,
    pub action: String,
    pub requested_value: String,
    pub applied_value: Option<String>,
    pub provider: String,
    pub status: String,
    pub message: String,
    pub profile_id: Option<String>,
}

/// Returns the immutable built-in template definitions.
pub fn builtin_profile_templates(now: &str) -> Vec<Profile> {
    vec![
        Profile {
            id: "builtin-power-saver".to_string(),
            name: "Power Saver".to_string(),
            description: "Maximize battery runtime with conservative CPU preference and lower display brightness.".to_string(),
            accent_color: "#4CCB91".to_string(),
            icon: "leaf".to_string(),
            is_builtin: true,
            builtin_kind: Some(BuiltInProfileKind::PowerSaver),
            is_favorite: true,
            ac_policy: PolicyBundle {
                cpu: CpuPolicy {
                    preference: CpuPowerPreference::PowerSaver,
                    max_processor_percent: 75,
                    boost_enabled: false,
                    soft_power_limit_watts: Some(25),
                },
                gpu: GpuPolicy {
                    mode: GpuPolicyMode::Eco,
                    soft_power_limit_watts: Some(25),
                },
                cooling: CoolingPolicy {
                    mode: CoolingMode::Silent,
                    custom_curve_enabled: false,
                },
                display: DisplayPolicy {
                    internal_brightness_percent: 55,
                    link_external_brightness: false,
                    target_refresh_hz: Some(60),
                },
                battery: BatteryPolicy {
                    battery_saver_enabled: true,
                    charge_limit_percent: Some(80),
                },
                thermal: ThermalPolicy {
                    soft_temp_target_c: 72,
                    reduce_power_near_target: true,
                },
            },
            battery_policy: PolicyBundle {
                cpu: CpuPolicy {
                    preference: CpuPowerPreference::PowerSaver,
                    max_processor_percent: 60,
                    boost_enabled: false,
                    soft_power_limit_watts: Some(18),
                },
                gpu: GpuPolicy {
                    mode: GpuPolicyMode::Eco,
                    soft_power_limit_watts: Some(20),
                },
                cooling: CoolingPolicy {
                    mode: CoolingMode::Silent,
                    custom_curve_enabled: false,
                },
                display: DisplayPolicy {
                    internal_brightness_percent: 40,
                    link_external_brightness: false,
                    target_refresh_hz: Some(60),
                },
                battery: BatteryPolicy {
                    battery_saver_enabled: true,
                    charge_limit_percent: Some(80),
                },
                thermal: ThermalPolicy {
                    soft_temp_target_c: 68,
                    reduce_power_near_target: true,
                },
            },
            automation_rules: AutomationRules {
                auto_on_ac: false,
                auto_on_battery: true,
            },
            created_at: now.to_string(),
            updated_at: now.to_string(),
        },
        Profile {
            id: "builtin-balanced".to_string(),
            name: "Balanced".to_string(),
            description: "Everyday acoustic and thermal balance with standard Windows and OEM automatic policy.".to_string(),
            accent_color: "#66B8FF".to_string(),
            icon: "scale".to_string(),
            is_builtin: true,
            builtin_kind: Some(BuiltInProfileKind::Balanced),
            is_favorite: true,
            ac_policy: PolicyBundle {
                cpu: CpuPolicy {
                    preference: CpuPowerPreference::Balanced,
                    max_processor_percent: 100,
                    boost_enabled: true,
                    soft_power_limit_watts: Some(45),
                },
                gpu: GpuPolicy {
                    mode: GpuPolicyMode::Standard,
                    soft_power_limit_watts: Some(45),
                },
                cooling: CoolingPolicy {
                    mode: CoolingMode::Standard,
                    custom_curve_enabled: false,
                },
                display: DisplayPolicy {
                    internal_brightness_percent: 70,
                    link_external_brightness: false,
                    target_refresh_hz: None,
                },
                battery: BatteryPolicy {
                    battery_saver_enabled: false,
                    charge_limit_percent: Some(80),
                },
                thermal: ThermalPolicy {
                    soft_temp_target_c: 82,
                    reduce_power_near_target: true,
                },
            },
            battery_policy: PolicyBundle {
                cpu: CpuPolicy {
                    preference: CpuPowerPreference::Balanced,
                    max_processor_percent: 85,
                    boost_enabled: true,
                    soft_power_limit_watts: Some(30),
                },
                gpu: GpuPolicy {
                    mode: GpuPolicyMode::Standard,
                    soft_power_limit_watts: Some(30),
                },
                cooling: CoolingPolicy {
                    mode: CoolingMode::Standard,
                    custom_curve_enabled: false,
                },
                display: DisplayPolicy {
                    internal_brightness_percent: 55,
                    link_external_brightness: false,
                    target_refresh_hz: Some(60),
                },
                battery: BatteryPolicy {
                    battery_saver_enabled: false,
                    charge_limit_percent: Some(80),
                },
                thermal: ThermalPolicy {
                    soft_temp_target_c: 78,
                    reduce_power_near_target: true,
                },
            },
            automation_rules: AutomationRules {
                auto_on_ac: true,
                auto_on_battery: false,
            },
            created_at: now.to_string(),
            updated_at: now.to_string(),
        },
        Profile {
            id: "builtin-performance".to_string(),
            name: "Performance".to_string(),
            description: "Favor sustained compute and gaming throughput within verified OEM safety limits.".to_string(),
            accent_color: "#8B83FF".to_string(),
            icon: "zap".to_string(),
            is_builtin: true,
            builtin_kind: Some(BuiltInProfileKind::Performance),
            is_favorite: true,
            ac_policy: PolicyBundle {
                cpu: CpuPolicy {
                    preference: CpuPowerPreference::Performance,
                    max_processor_percent: 100,
                    boost_enabled: true,
                    soft_power_limit_watts: Some(65),
                },
                gpu: GpuPolicy {
                    mode: GpuPolicyMode::Performance,
                    soft_power_limit_watts: Some(65),
                },
                cooling: CoolingPolicy {
                    mode: CoolingMode::Performance,
                    custom_curve_enabled: false,
                },
                display: DisplayPolicy {
                    internal_brightness_percent: 85,
                    link_external_brightness: false,
                    target_refresh_hz: None,
                },
                battery: BatteryPolicy {
                    battery_saver_enabled: false,
                    charge_limit_percent: Some(100),
                },
                thermal: ThermalPolicy {
                    soft_temp_target_c: 88,
                    reduce_power_near_target: true,
                },
            },
            battery_policy: PolicyBundle {
                cpu: CpuPolicy {
                    preference: CpuPowerPreference::Balanced,
                    max_processor_percent: 90,
                    boost_enabled: true,
                    soft_power_limit_watts: Some(35),
                },
                gpu: GpuPolicy {
                    mode: GpuPolicyMode::Standard,
                    soft_power_limit_watts: Some(35),
                },
                cooling: CoolingPolicy {
                    mode: CoolingMode::Standard,
                    custom_curve_enabled: false,
                },
                display: DisplayPolicy {
                    internal_brightness_percent: 65,
                    link_external_brightness: false,
                    target_refresh_hz: None,
                },
                battery: BatteryPolicy {
                    battery_saver_enabled: false,
                    charge_limit_percent: Some(80),
                },
                thermal: ThermalPolicy {
                    soft_temp_target_c: 82,
                    reduce_power_near_target: true,
                },
            },
            automation_rules: AutomationRules::default(),
            created_at: now.to_string(),
            updated_at: now.to_string(),
        },
        Profile {
            id: "builtin-custom".to_string(),
            name: "Custom".to_string(),
            description: "User-tunable template validated against verified device capabilities before applying.".to_string(),
            accent_color: "#F2B85B".to_string(),
            icon: "sliders".to_string(),
            is_builtin: true,
            builtin_kind: Some(BuiltInProfileKind::Custom),
            is_favorite: true,
            ac_policy: PolicyBundle {
                cpu: CpuPolicy {
                    preference: CpuPowerPreference::Balanced,
                    max_processor_percent: 95,
                    boost_enabled: true,
                    soft_power_limit_watts: Some(50),
                },
                gpu: GpuPolicy {
                    mode: GpuPolicyMode::Standard,
                    soft_power_limit_watts: Some(50),
                },
                cooling: CoolingPolicy {
                    mode: CoolingMode::Standard,
                    custom_curve_enabled: false,
                },
                display: DisplayPolicy {
                    internal_brightness_percent: 75,
                    link_external_brightness: false,
                    target_refresh_hz: None,
                },
                battery: BatteryPolicy {
                    battery_saver_enabled: false,
                    charge_limit_percent: Some(80),
                },
                thermal: ThermalPolicy {
                    soft_temp_target_c: 84,
                    reduce_power_near_target: true,
                },
            },
            battery_policy: PolicyBundle {
                cpu: CpuPolicy {
                    preference: CpuPowerPreference::PowerSaver,
                    max_processor_percent: 75,
                    boost_enabled: false,
                    soft_power_limit_watts: Some(25),
                },
                gpu: GpuPolicy {
                    mode: GpuPolicyMode::Eco,
                    soft_power_limit_watts: Some(25),
                },
                cooling: CoolingPolicy {
                    mode: CoolingMode::Silent,
                    custom_curve_enabled: false,
                },
                display: DisplayPolicy {
                    internal_brightness_percent: 50,
                    link_external_brightness: false,
                    target_refresh_hz: Some(60),
                },
                battery: BatteryPolicy {
                    battery_saver_enabled: true,
                    charge_limit_percent: Some(80),
                },
                thermal: ThermalPolicy {
                    soft_temp_target_c: 76,
                    reduce_power_near_target: true,
                },
            },
            automation_rules: AutomationRules::default(),
            created_at: now.to_string(),
            updated_at: now.to_string(),
        },
    ]
}
