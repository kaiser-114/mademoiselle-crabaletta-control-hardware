use std::sync::Arc;

use chrono::Utc;
use uuid::Uuid;

use crate::domain::device::PowerSource;
use crate::domain::profile::{
    ActionHistoryEntry, ApplyReport, ApplyStatus, CoolingMode, Profile, ProfileInput,
};
use crate::error::{FurinaError, FurinaResult};
use crate::providers::traits::{DisplayProvider, ProfileControlProvider, TelemetryProvider};
use crate::storage::{ActionRecord, Database};

use super::capability_registry::CapabilityRegistry;
use super::validation::{validate_brightness, validate_profile_input};

/// Coordinates profile persistence, validation, capability gating, and rollback.
pub struct ProfileEngine {
    db: Arc<Database>,
    capabilities: Arc<CapabilityRegistry>,
    control_provider: Arc<dyn ProfileControlProvider>,
    display_provider: Arc<dyn DisplayProvider>,
    telemetry_provider: Arc<dyn TelemetryProvider>,
}

impl ProfileEngine {
    pub fn new(
        db: Arc<Database>,
        capabilities: Arc<CapabilityRegistry>,
        control_provider: Arc<dyn ProfileControlProvider>,
        display_provider: Arc<dyn DisplayProvider>,
        telemetry_provider: Arc<dyn TelemetryProvider>,
    ) -> Self {
        Self {
            db,
            capabilities,
            control_provider,
            display_provider,
            telemetry_provider,
        }
    }

    pub fn list_profiles(&self) -> FurinaResult<Vec<Profile>> {
        self.db.list_profiles()
    }

    pub fn active_profile_id(&self) -> FurinaResult<String> {
        Ok(self
            .db
            .get_active_profile_id()?
            .unwrap_or_else(|| "builtin-balanced".to_string()))
    }

    pub fn active_profile(&self) -> FurinaResult<Profile> {
        let id = self.active_profile_id()?;
        if let Some(profile) = self.db.get_profile(&id)? {
            return Ok(profile);
        }
        self.db
            .get_profile("builtin-balanced")?
            .ok_or_else(|| FurinaError::NotFound("Default Balanced profile missing".to_string()))
    }

    pub fn create_profile(&self, input: ProfileInput) -> FurinaResult<Profile> {
        let clean = validate_profile_input(&input)?;
        self.ensure_unique_name(&clean.name, None)?;
        let now = Utc::now().to_rfc3339();
        let profile = Profile {
            id: format!("custom-{}", Uuid::new_v4()),
            name: clean.name,
            description: clean.description,
            accent_color: clean.accent_color,
            icon: clean.icon,
            is_builtin: false,
            builtin_kind: None,
            is_favorite: clean.is_favorite,
            ac_policy: clean.ac_policy,
            battery_policy: clean.battery_policy,
            automation_rules: clean.automation_rules,
            created_at: now.clone(),
            updated_at: now,
        };
        self.db.upsert_profile(&profile)?;
        self.db.record_action(&ActionRecord {
            action: "create_profile",
            requested_value: &profile.name,
            applied_value: Some(&profile.id),
            provider: "SQLite",
            status: "success",
            message: "Created custom profile",
            profile_id: Some(&profile.id),
        })?;
        Ok(profile)
    }

    pub fn update_profile(&self, profile_id: &str, input: ProfileInput) -> FurinaResult<Profile> {
        let existing = self
            .db
            .get_profile(profile_id)?
            .ok_or_else(|| FurinaError::NotFound(format!("Profile '{profile_id}'")))?;
        let clean = validate_profile_input(&input)?;

        let final_name = if existing.is_builtin {
            existing.name.clone()
        } else {
            self.ensure_unique_name(&clean.name, Some(profile_id))?;
            clean.name
        };

        let updated = Profile {
            id: existing.id,
            name: final_name,
            description: clean.description,
            accent_color: clean.accent_color,
            icon: clean.icon,
            is_builtin: existing.is_builtin,
            builtin_kind: existing.builtin_kind,
            is_favorite: clean.is_favorite,
            ac_policy: clean.ac_policy,
            battery_policy: clean.battery_policy,
            automation_rules: clean.automation_rules,
            created_at: existing.created_at,
            updated_at: Utc::now().to_rfc3339(),
        };
        self.db.upsert_profile(&updated)?;
        self.db.record_action(&ActionRecord {
            action: "update_profile",
            requested_value: &updated.name,
            applied_value: Some(&updated.id),
            provider: "SQLite",
            status: "success",
            message: "Updated profile configuration",
            profile_id: Some(&updated.id),
        })?;
        Ok(updated)
    }

    pub fn duplicate_profile(
        &self,
        source_id: &str,
        new_name: Option<String>,
    ) -> FurinaResult<Profile> {
        let source = self
            .db
            .get_profile(source_id)?
            .ok_or_else(|| FurinaError::NotFound(format!("Profile '{source_id}'")))?;

        let candidate_name = match new_name {
            Some(n) if !n.trim().is_empty() => n.trim().to_string(),
            _ => self.next_copy_name(&source.name)?,
        };

        self.create_profile(ProfileInput {
            name: candidate_name,
            description: source.description,
            accent_color: source.accent_color,
            icon: source.icon,
            is_favorite: false,
            ac_policy: source.ac_policy,
            battery_policy: source.battery_policy,
            automation_rules: source.automation_rules,
        })
    }

    pub fn delete_profile(&self, profile_id: &str) -> FurinaResult<()> {
        let active_id = self.active_profile_id()?;
        self.db.delete_profile(profile_id)?;
        if active_id == profile_id {
            self.db.set_active_profile_id("builtin-balanced")?;
        }
        self.db.record_action(&ActionRecord {
            action: "delete_profile",
            requested_value: profile_id,
            applied_value: None,
            provider: "SQLite",
            status: "success",
            message: "Deleted custom profile",
            profile_id: None,
        })?;
        Ok(())
    }

    pub fn export_profile_json(&self, profile_id: &str) -> FurinaResult<String> {
        let profile = self
            .db
            .get_profile(profile_id)?
            .ok_or_else(|| FurinaError::NotFound(format!("Profile '{profile_id}'")))?;
        Ok(serde_json::to_string_pretty(&profile)?)
    }

    pub fn import_profile_json(&self, raw_json: &str) -> FurinaResult<Profile> {
        if raw_json.len() > 64 * 1024 {
            return Err(FurinaError::Validation(
                "Profile JSON payload exceeds 64 KB safety limit".to_string(),
            ));
        }
        let parsed: Profile = serde_json::from_str(raw_json)?;
        let candidate_name = self.ensure_available_import_name(&parsed.name)?;
        self.create_profile(ProfileInput {
            name: candidate_name,
            description: parsed.description,
            accent_color: parsed.accent_color,
            icon: parsed.icon,
            is_favorite: parsed.is_favorite,
            ac_policy: parsed.ac_policy,
            battery_policy: parsed.battery_policy,
            automation_rules: parsed.automation_rules,
        })
    }

    /// Activates `profile_id` for the current power source, rolling back on provider error.
    pub fn activate_profile(&self, profile_id: &str) -> FurinaResult<ApplyReport> {
        self.capabilities
            .require_controllable("cpu.power_policy.write")?;

        let previous = self.active_profile().ok();
        let target = self
            .db
            .get_profile(profile_id)?
            .ok_or_else(|| FurinaError::NotFound(format!("Profile '{profile_id}'")))?;

        let snapshot = self.telemetry_provider.read_snapshot()?;
        let policy = match snapshot.power_source {
            PowerSource::Battery => &target.battery_policy,
            PowerSource::Ac | PowerSource::Unknown => &target.ac_policy,
        };

        if policy.cooling.custom_curve_enabled {
            self.capabilities.require_controllable("fan.curve.write")?;
        }

        match self.control_provider.apply_policy(&target.name, policy) {
            Ok(report) => {
                self.db.set_active_profile_id(&target.id)?;
                self.db.record_action(&ActionRecord {
                    action: "activate_profile",
                    requested_value: &target.name,
                    applied_value: report.applied_value.as_deref(),
                    provider: &report.provider,
                    status: "success",
                    message: &report.message,
                    profile_id: Some(&target.id),
                })?;
                Ok(report)
            }
            Err(err) => {
                // Attempt rollback to the previously active profile policy.
                let mut rollback_note = String::new();
                if let Some(prev) = previous {
                    let prev_policy = match snapshot.power_source {
                        PowerSource::Battery => &prev.battery_policy,
                        PowerSource::Ac | PowerSource::Unknown => &prev.ac_policy,
                    };
                    match self.control_provider.apply_policy(&prev.name, prev_policy) {
                        Ok(_) => {
                            let _ = self.db.set_active_profile_id(&prev.id);
                            rollback_note = format!(" Rolled back to '{}'.", prev.name);
                        }
                        Err(rb_err) => {
                            rollback_note = format!(" Rollback also failed: {rb_err}.");
                        }
                    }
                }
                let full_msg = format!("{err}{rollback_note}");
                let _ = self.db.record_action(&ActionRecord {
                    action: "activate_profile",
                    requested_value: &target.name,
                    applied_value: None,
                    provider: "Provider",
                    status: "failed_rolled_back",
                    message: &full_msg,
                    profile_id: Some(&target.id),
                });
                Err(FurinaError::Provider {
                    provider: "ProfileEngine".to_string(),
                    message: full_msg,
                })
            }
        }
    }

    pub fn set_cooling_mode(&self, mode: CoolingMode) -> FurinaResult<ApplyReport> {
        self.capabilities
            .require_controllable("fan.profile.write")?;
        let report = self.control_provider.set_cooling_mode(mode)?;
        self.db.record_action(&ActionRecord {
            action: "set_cooling_mode",
            requested_value: &report.requested_value,
            applied_value: report.applied_value.as_deref(),
            provider: &report.provider,
            status: "success",
            message: &report.message,
            profile_id: None,
        })?;
        Ok(report)
    }

    pub fn set_display_brightness(&self, display_id: &str, value: u8) -> FurinaResult<ApplyReport> {
        let clean = validate_brightness(value)?;
        let cap_id = if display_id == "internal-panel-1" {
            "display.internal_brightness.write"
        } else {
            "display.external_brightness.write"
        };
        if self.capabilities.require_controllable(cap_id).is_err()
            && cap_id == "display.external_brightness.write"
        {
            let _ = self.capabilities.refresh();
            self.capabilities.require_controllable(cap_id)?;
        } else {
            self.capabilities.require_controllable(cap_id)?;
        }
        let report = self.display_provider.set_brightness(display_id, clean)?;
        let req_val = format!("{display_id}:{clean}%");
        self.db.record_action(&ActionRecord {
            action: "set_display_brightness",
            requested_value: &req_val,
            applied_value: report.applied_value.as_deref(),
            provider: &report.provider,
            status: "success",
            message: &report.message,
            profile_id: None,
        })?;
        Ok(report)
    }

    pub fn restore_builtin_defaults(&self) -> FurinaResult<ApplyReport> {
        self.db.restore_builtin_defaults()?;
        let report = self.activate_profile("builtin-balanced")?;
        self.db.record_action(&ActionRecord {
            action: "restore_builtin_defaults",
            requested_value: "builtin-balanced",
            applied_value: Some("Balanced"),
            provider: &report.provider,
            status: "success",
            message: "Restored built-in templates and activated Balanced",
            profile_id: Some("builtin-balanced"),
        })?;
        Ok(ApplyReport {
            action: "restore_builtin_defaults".to_string(),
            status: ApplyStatus::Success,
            message: "Built-in profiles restored and Balanced activated.".to_string(),
            ..report
        })
    }

    pub fn action_history(&self, limit: usize) -> FurinaResult<Vec<ActionHistoryEntry>> {
        self.db.list_action_history(limit)
    }

    fn ensure_unique_name(&self, name: &str, ignore_id: Option<&str>) -> FurinaResult<()> {
        let lower = name.to_lowercase();
        for profile in self.db.list_profiles()? {
            if Some(profile.id.as_str()) == ignore_id {
                continue;
            }
            if profile.name.to_lowercase() == lower {
                return Err(FurinaError::Validation(format!(
                    "A profile named '{}' already exists",
                    profile.name
                )));
            }
        }
        Ok(())
    }

    fn next_copy_name(&self, base: &str) -> FurinaResult<String> {
        let profiles = self.db.list_profiles()?;
        for idx in 1..=99 {
            let candidate = if idx == 1 {
                format!("{base} Copy")
            } else {
                format!("{base} Copy {idx}")
            };
            if !profiles
                .iter()
                .any(|p| p.name.eq_ignore_ascii_case(&candidate))
            {
                return Ok(candidate);
            }
        }
        Ok(format!("{base} {}", &Uuid::new_v4().to_string()[..6]))
    }

    fn ensure_available_import_name(&self, base: &str) -> FurinaResult<String> {
        let trimmed = base.trim();
        let profiles = self.db.list_profiles()?;
        if !profiles
            .iter()
            .any(|p| p.name.eq_ignore_ascii_case(trimmed))
        {
            return Ok(trimmed.to_string());
        }
        self.next_copy_name(trimmed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::mock::MockHardwareProvider;
    use crate::providers::traits::CapabilityProvider;

    fn build_test_engine() -> (ProfileEngine, Arc<MockHardwareProvider>) {
        let db = Arc::new(Database::open_in_memory().expect("db"));
        let mock = Arc::new(MockHardwareProvider::new());
        let caps = Arc::new(CapabilityRegistry::new(
            mock.discover_capabilities().expect("caps"),
        ));
        let engine = ProfileEngine::new(db, caps, mock.clone(), mock.clone(), mock.clone());
        (engine, mock)
    }

    #[test]
    fn crud_duplicate_and_export_import_work() {
        let (engine, _) = build_test_engine();
        let created = engine
            .duplicate_profile("builtin-balanced", Some("Gaming Night".to_string()))
            .expect("duplicate");
        assert!(!created.is_builtin);
        assert_eq!(created.name, "Gaming Night");

        let exported = engine.export_profile_json(&created.id).expect("export");
        let imported = engine.import_profile_json(&exported).expect("import");
        assert_ne!(imported.id, created.id);
        assert_eq!(imported.name, "Gaming Night Copy");

        engine.delete_profile(&created.id).expect("delete");
        engine.delete_profile(&imported.id).expect("delete import");
    }

    #[test]
    fn rolls_back_active_profile_on_provider_failure() {
        let (engine, mock) = build_test_engine();
        assert_eq!(
            engine.active_profile_id().expect("active"),
            "builtin-balanced"
        );

        mock.set_fail_next_policy_apply(true);
        let err = engine
            .activate_profile("builtin-performance")
            .expect_err("simulated provider failure");
        assert!(matches!(err, FurinaError::Provider { .. }));
        assert_eq!(
            engine.active_profile_id().expect("active after rollback"),
            "builtin-balanced"
        );
    }
}
