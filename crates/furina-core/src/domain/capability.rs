use serde::{Deserialize, Serialize};

/// Verification state of a hardware capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityStatus {
    Supported,
    Unsupported,
    Unknown,
    PermissionRequired,
    Error,
    Mock,
}

/// Confidence level assigned during hardware discovery.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityConfidence {
    Verified,
    BestEffort,
    Unavailable,
}

/// Single capability descriptor exposed to UI and gating logic.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityEntry {
    pub id: String,
    pub label: String,
    pub category: String,
    pub status: CapabilityStatus,
    pub supported: bool,
    pub available: bool,
    pub controllable: bool,
    pub source: String,
    pub confidence: CapabilityConfidence,
    pub reason: String,
    pub last_checked_at: String,
}

/// Full capability snapshot for the current host.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceCapabilities {
    pub mode_label: String,
    pub is_mock: bool,
    pub capabilities: Vec<CapabilityEntry>,
}

impl DeviceCapabilities {
    pub fn find(&self, id: &str) -> Option<&CapabilityEntry> {
        self.capabilities.iter().find(|entry| entry.id == id)
    }
}
