use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

use serde::Serialize;

use crate::domain::capability::DeviceCapabilities;
use crate::domain::device::DeviceIdentity;
use crate::domain::profile::{ActionHistoryEntry, Profile};
use crate::domain::settings::AppSettings;
use crate::domain::telemetry::{TelemetryHistoryPoint, TelemetrySnapshot};
use crate::error::FurinaResult;
use crate::providers::mock::MockHardwareProvider;
use crate::providers::real::WindowsHardwareProvider;
use crate::providers::traits::{CapabilityProvider, DeviceInfoProvider, TelemetryProvider};
use crate::providers::windows::autostart::{is_windows_autostart_enabled, sync_windows_autostart};
use crate::storage::Database;

use super::capability_registry::CapabilityRegistry;
use super::profile_engine::ProfileEngine;
use super::validation::validate_settings;

pub const EVENT_TELEMETRY_UPDATED: &str = "furina://telemetry";
pub const EVENT_STATE_CHANGED: &str = "furina://state-changed";

/// Payload returned on initial bootstrap and emitted when state changes.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BootstrapState {
    pub device: DeviceIdentity,
    pub capabilities: DeviceCapabilities,
    pub profiles: Vec<Profile>,
    pub active_profile_id: String,
    pub settings: AppSettings,
    pub telemetry: TelemetrySnapshot,
    pub history: Vec<TelemetryHistoryPoint>,
    pub action_history: Vec<ActionHistoryEntry>,
}

/// Shared single-source-of-truth application state across Main UI, Quick Panel, and Tray.
pub struct AppState {
    pub db: Arc<Database>,
    pub capabilities: Arc<CapabilityRegistry>,
    pub profile_engine: Arc<ProfileEngine>,
    pub telemetry_provider: Arc<dyn TelemetryProvider>,
    pub device_info_provider: Arc<dyn DeviceInfoProvider>,
    pub is_mock: bool,
    pub is_shutting_down: AtomicBool,
    polling_interval_ms: AtomicU64,
    graph_retention_points: AtomicUsize,
    sample_counter: AtomicU64,
}

impl AppState {
    /// Initializes Furina with real Windows + NVIDIA NVML + Read-Only ASUS WMI providers lazily.
    ///
    /// Defers WMI/NVML probing until Dashboard, Quick Panel, or profile activation requests it.
    pub fn initialize_real(db: Arc<Database>) -> FurinaResult<Self> {
        let provider = Arc::new(WindowsHardwareProvider::new());
        let mut settings = db.get_settings()?;
        settings.start_with_windows = is_windows_autostart_enabled();

        let capabilities = Arc::new(CapabilityRegistry::lazy(provider.clone()));
        let profile_engine = Arc::new(ProfileEngine::new(
            db.clone(),
            capabilities.clone(),
            provider.clone(),
            provider.clone(),
            provider.clone(),
        ));

        Ok(Self {
            db,
            capabilities,
            profile_engine,
            telemetry_provider: provider.clone(),
            device_info_provider: provider,
            is_mock: false,
            is_shutting_down: AtomicBool::new(false),
            polling_interval_ms: AtomicU64::new(settings.polling_interval_ms),
            graph_retention_points: AtomicUsize::new(settings.graph_retention_points),
            sample_counter: AtomicU64::new(0),
        })
    }

    /// Initializes Furina with `MockHardwareProvider` for deterministic tests and `--mock` runs.
    pub fn initialize_mock(db: Arc<Database>) -> FurinaResult<Self> {
        let mock = Arc::new(MockHardwareProvider::new());
        let discovered = mock.discover_capabilities()?;
        let identity = mock.read_device_identity()?;
        let fingerprint = format!("{}:{}", identity.model, identity.bios_version);
        db.record_capability_snapshot(&fingerprint, &discovered)?;

        let settings = db.get_settings()?;
        let capabilities = Arc::new(CapabilityRegistry::new(discovered));
        let profile_engine = Arc::new(ProfileEngine::new(
            db.clone(),
            capabilities.clone(),
            mock.clone(),
            mock.clone(),
            mock.clone(),
        ));

        if let Ok(active) = profile_engine.active_profile() {
            let _ = profile_engine.activate_profile(&active.id);
        }

        Ok(Self {
            db,
            capabilities,
            profile_engine,
            telemetry_provider: mock.clone(),
            device_info_provider: mock,
            is_mock: true,
            is_shutting_down: AtomicBool::new(false),
            polling_interval_ms: AtomicU64::new(settings.polling_interval_ms),
            graph_retention_points: AtomicUsize::new(settings.graph_retention_points),
            sample_counter: AtomicU64::new(0),
        })
    }

    pub fn polling_interval_ms(&self) -> u64 {
        self.polling_interval_ms.load(Ordering::Relaxed)
    }

    pub fn bootstrap_state(&self) -> FurinaResult<BootstrapState> {
        let mut settings = self.db.get_settings()?;
        if !self.is_mock {
            settings.start_with_windows = is_windows_autostart_enabled();
        }
        let telemetry = self.telemetry_provider.read_snapshot()?;
        Ok(BootstrapState {
            device: self.device_info_provider.read_device_identity()?,
            capabilities: self.capabilities.get_all()?,
            profiles: self.profile_engine.list_profiles()?,
            active_profile_id: self.profile_engine.active_profile_id()?,
            settings: settings.clone(),
            telemetry,
            history: self
                .db
                .list_telemetry_history(settings.graph_retention_points)?,
            action_history: self.profile_engine.action_history(30)?,
        })
    }

    pub fn sample_and_record_telemetry(&self) -> FurinaResult<TelemetrySnapshot> {
        let snapshot = self.telemetry_provider.read_snapshot()?;
        let retention = self.graph_retention_points.load(Ordering::Relaxed);
        let point = TelemetryHistoryPoint {
            timestamp: snapshot.captured_at.clone(),
            cpu_temp_c: snapshot.cpu_temp_c.value.unwrap_or(0.0),
            gpu_temp_c: snapshot.gpu_temp_c.value.unwrap_or(0.0),
            cpu_power_watts: snapshot.cpu_power_watts.value.unwrap_or(0.0),
            gpu_power_watts: snapshot.gpu_power_watts.value.unwrap_or(0.0),
            cpu_usage_percent: snapshot.cpu_usage_percent.value.unwrap_or(0.0),
            gpu_usage_percent: snapshot.gpu_usage_percent.value.unwrap_or(0.0),
        };
        self.db.append_telemetry_sample(&point, retention)?;

        let count = self.sample_counter.fetch_add(1, Ordering::Relaxed) + 1;
        if count.is_multiple_of(40) {
            let _ = self.db.checkpoint_wal();
        }
        Ok(snapshot)
    }

    pub fn update_settings(&self, next: AppSettings) -> FurinaResult<AppSettings> {
        let clean = validate_settings(&next)?;
        if !self.is_mock {
            sync_windows_autostart(clean.start_with_windows)?;
        }
        self.db.save_settings(&clean)?;
        self.polling_interval_ms
            .store(clean.polling_interval_ms, Ordering::Relaxed);
        self.graph_retention_points
            .store(clean.graph_retention_points, Ordering::Relaxed);
        let req_val = format!(
            "polling={}ms, autostart={}",
            clean.polling_interval_ms, clean.start_with_windows
        );
        self.db.record_action(&crate::storage::ActionRecord {
            action: "update_settings",
            requested_value: &req_val,
            applied_value: Some("saved"),
            provider: if self.is_mock {
                "SQLite"
            } else {
                "SQLite + WindowsAutostart"
            },
            status: "success",
            message: "Updated application settings",
            profile_id: None,
        })?;
        Ok(clean)
    }

    pub fn mark_shutting_down(&self) {
        self.is_shutting_down.store(true, Ordering::SeqCst);
    }

    pub fn is_shutting_down(&self) -> bool {
        self.is_shutting_down.load(Ordering::SeqCst)
    }
}
