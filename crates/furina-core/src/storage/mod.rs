use std::path::Path;
use std::sync::Mutex;

use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};

use crate::domain::capability::DeviceCapabilities;
use crate::domain::profile::{
    builtin_profile_templates, ActionHistoryEntry, AutomationRules, BatteryPolicy,
    BuiltInProfileKind, CoolingPolicy, CpuPolicy, DisplayPolicy, GpuPolicy, PolicyBundle, Profile,
    ThermalPolicy,
};
use crate::domain::settings::AppSettings;
use crate::domain::telemetry::TelemetryHistoryPoint;
use crate::error::{FurinaError, FurinaResult};

const CURRENT_SCHEMA_VERSION: i64 = 1;
const ACTIVE_PROFILE_KEY: &str = "active_profile_id";
const APP_SETTINGS_KEY: &str = "app_settings";

/// Input record for appending an entry to `action_history`.
pub struct ActionRecord<'a> {
    pub action: &'a str,
    pub requested_value: &'a str,
    pub applied_value: Option<&'a str>,
    pub provider: &'a str,
    pub status: &'a str,
    pub message: &'a str,
    pub profile_id: Option<&'a str>,
}

/// Thread-safe SQLite repository for Furina Control Center.
pub struct Database {
    conn: Mutex<Connection>,
}

impl Database {
    /// Opens (or creates) a persistent SQLite database at `path` and runs migrations.
    pub fn open(path: &Path) -> FurinaResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                FurinaError::Internal(format!("Failed to create database directory: {e}"))
            })?;
        }
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let db = Self {
            conn: Mutex::new(conn),
        };
        db.migrate()?;
        db.seed_defaults()?;
        Ok(db)
    }

    /// Opens an in-memory SQLite database for deterministic unit testing.
    pub fn open_in_memory() -> FurinaResult<Self> {
        let conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let db = Self {
            conn: Mutex::new(conn),
        };
        db.migrate()?;
        db.seed_defaults()?;
        Ok(db)
    }

    fn with_conn<T>(&self, f: impl FnOnce(&Connection) -> FurinaResult<T>) -> FurinaResult<T> {
        let guard = self
            .conn
            .lock()
            .map_err(|_| FurinaError::Internal("Database mutex poisoned".to_string()))?;
        f(&guard)
    }

    fn migrate(&self) -> FurinaResult<()> {
        self.with_conn(|conn| {
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS schema_migrations (
                    version INTEGER PRIMARY KEY,
                    applied_at TEXT NOT NULL
                );",
            )?;

            let current_version: i64 = conn
                .query_row(
                    "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
                    [],
                    |row| row.get(0),
                )
                .unwrap_or(0);

            if current_version < 1 {
                conn.execute_batch(
                    "BEGIN;
                    CREATE TABLE IF NOT EXISTS profiles (
                        id TEXT PRIMARY KEY,
                        name TEXT NOT NULL UNIQUE,
                        description TEXT NOT NULL,
                        accent_color TEXT NOT NULL,
                        icon TEXT NOT NULL,
                        is_builtin INTEGER NOT NULL DEFAULT 0,
                        builtin_kind TEXT,
                        is_favorite INTEGER NOT NULL DEFAULT 0,
                        automation_rules_json TEXT NOT NULL,
                        created_at TEXT NOT NULL,
                        updated_at TEXT NOT NULL
                    );

                    CREATE TABLE IF NOT EXISTS profile_policies (
                        profile_id TEXT NOT NULL,
                        power_source TEXT NOT NULL CHECK(power_source IN ('ac', 'battery')),
                        cpu_policy_json TEXT NOT NULL,
                        gpu_policy_json TEXT NOT NULL,
                        cooling_policy_json TEXT NOT NULL,
                        display_policy_json TEXT NOT NULL,
                        battery_policy_json TEXT NOT NULL,
                        thermal_policy_json TEXT NOT NULL,
                        PRIMARY KEY (profile_id, power_source),
                        FOREIGN KEY (profile_id) REFERENCES profiles(id) ON DELETE CASCADE
                    );

                    CREATE TABLE IF NOT EXISTS app_settings (
                        key TEXT PRIMARY KEY,
                        value_json TEXT NOT NULL,
                        updated_at TEXT NOT NULL
                    );

                    CREATE TABLE IF NOT EXISTS hardware_capabilities (
                        id INTEGER PRIMARY KEY AUTOINCREMENT,
                        device_fingerprint TEXT NOT NULL,
                        captured_at TEXT NOT NULL,
                        capabilities_json TEXT NOT NULL
                    );

                    CREATE TABLE IF NOT EXISTS action_history (
                        id INTEGER PRIMARY KEY AUTOINCREMENT,
                        timestamp TEXT NOT NULL,
                        action TEXT NOT NULL,
                        requested_value TEXT NOT NULL,
                        applied_value TEXT,
                        provider TEXT NOT NULL,
                        status TEXT NOT NULL,
                        message TEXT NOT NULL,
                        profile_id TEXT
                    );

                    CREATE TABLE IF NOT EXISTS telemetry_samples (
                        id INTEGER PRIMARY KEY AUTOINCREMENT,
                        timestamp TEXT NOT NULL,
                        cpu_temp_c REAL NOT NULL,
                        gpu_temp_c REAL NOT NULL,
                        cpu_power_watts REAL NOT NULL,
                        gpu_power_watts REAL NOT NULL,
                        cpu_usage_percent REAL NOT NULL,
                        gpu_usage_percent REAL NOT NULL
                    );
                    COMMIT;",
                )?;

                conn.execute(
                    "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, ?2)",
                    params![CURRENT_SCHEMA_VERSION, Utc::now().to_rfc3339()],
                )?;
            }
            Ok(())
        })
    }

    fn seed_defaults(&self) -> FurinaResult<()> {
        let now = Utc::now().to_rfc3339();
        let templates = builtin_profile_templates(&now);

        for profile in &templates {
            if self.get_profile(&profile.id)?.is_none() {
                self.upsert_profile(profile)?;
            }
        }

        if self.get_active_profile_id()?.is_none() {
            self.set_active_profile_id("builtin-balanced")?;
        }

        if self.get_raw_setting(APP_SETTINGS_KEY)?.is_none() {
            self.save_settings(&AppSettings::default())?;
        }

        Ok(())
    }

    /// Restores built-in profile definitions while preserving user-created custom profiles.
    pub fn restore_builtin_defaults(&self) -> FurinaResult<()> {
        let now = Utc::now().to_rfc3339();
        for profile in builtin_profile_templates(&now) {
            self.upsert_profile(&profile)?;
        }
        Ok(())
    }

    pub fn schema_version(&self) -> FurinaResult<i64> {
        self.with_conn(|conn| {
            let v = conn.query_row(
                "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
                [],
                |row| row.get(0),
            )?;
            Ok(v)
        })
    }

    /// Checkpoints SQLite WAL to bound disk growth during continuous polling.
    pub fn checkpoint_wal(&self) -> FurinaResult<()> {
        self.with_conn(|conn| {
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
            Ok(())
        })
    }

    pub fn list_profiles(&self) -> FurinaResult<Vec<Profile>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, name, description, accent_color, icon, is_builtin, builtin_kind, is_favorite, automation_rules_json, created_at, updated_at
                 FROM profiles
                 ORDER BY is_builtin DESC, is_favorite DESC, name ASC",
            )?;

            let rows = stmt.query_map([], |row| {
                let builtin_kind_str: Option<String> = row.get(6)?;
                let automation_json: String = row.get(8)?;
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, i64>(5)? != 0,
                    builtin_kind_str,
                    row.get::<_, i64>(7)? != 0,
                    automation_json,
                    row.get::<_, String>(9)?,
                    row.get::<_, String>(10)?,
                ))
            })?;

            let mut profiles = Vec::new();
            for item in rows {
                let (
                    id,
                    name,
                    description,
                    accent_color,
                    icon,
                    is_builtin,
                    builtin_kind_str,
                    is_favorite,
                    automation_json,
                    created_at,
                    updated_at,
                ) = item?;

                let builtin_kind = builtin_kind_str
                    .as_deref()
                    .and_then(|s| serde_json::from_str::<BuiltInProfileKind>(&format!("\"{s}\"")).ok());
                let automation_rules: AutomationRules = serde_json::from_str(&automation_json)?;
                let ac_policy = Self::load_policy_bundle(conn, &id, "ac")?;
                let battery_policy = Self::load_policy_bundle(conn, &id, "battery")?;

                profiles.push(Profile {
                    id,
                    name,
                    description,
                    accent_color,
                    icon,
                    is_builtin,
                    builtin_kind,
                    is_favorite,
                    ac_policy,
                    battery_policy,
                    automation_rules,
                    created_at,
                    updated_at,
                });
            }

            Ok(profiles)
        })
    }

    pub fn get_profile(&self, profile_id: &str) -> FurinaResult<Option<Profile>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, name, description, accent_color, icon, is_builtin, builtin_kind, is_favorite, automation_rules_json, created_at, updated_at
                 FROM profiles WHERE id = ?1",
            )?;

            let row = stmt
                .query_row(params![profile_id], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, i64>(5)? != 0,
                        row.get::<_, Option<String>>(6)?,
                        row.get::<_, i64>(7)? != 0,
                        row.get::<_, String>(8)?,
                        row.get::<_, String>(9)?,
                        row.get::<_, String>(10)?,
                    ))
                })
                .optional()?;

            let Some((
                id,
                name,
                description,
                accent_color,
                icon,
                is_builtin,
                builtin_kind_str,
                is_favorite,
                automation_json,
                created_at,
                updated_at,
            )) = row
            else {
                return Ok(None);
            };

            let builtin_kind = builtin_kind_str
                .as_deref()
                .and_then(|s| serde_json::from_str::<BuiltInProfileKind>(&format!("\"{s}\"")).ok());
            let automation_rules: AutomationRules = serde_json::from_str(&automation_json)?;
            let ac_policy = Self::load_policy_bundle(conn, &id, "ac")?;
            let battery_policy = Self::load_policy_bundle(conn, &id, "battery")?;

            Ok(Some(Profile {
                id,
                name,
                description,
                accent_color,
                icon,
                is_builtin,
                builtin_kind,
                is_favorite,
                ac_policy,
                battery_policy,
                automation_rules,
                created_at,
                updated_at,
            }))
        })
    }

    fn load_policy_bundle(
        conn: &Connection,
        profile_id: &str,
        power_source: &str,
    ) -> FurinaResult<PolicyBundle> {
        let row = conn.query_row(
            "SELECT cpu_policy_json, gpu_policy_json, cooling_policy_json, display_policy_json, battery_policy_json, thermal_policy_json
             FROM profile_policies WHERE profile_id = ?1 AND power_source = ?2",
            params![profile_id, power_source],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                ))
            },
        )?;

        let cpu: CpuPolicy = serde_json::from_str(&row.0)?;
        let gpu: GpuPolicy = serde_json::from_str(&row.1)?;
        let cooling: CoolingPolicy = serde_json::from_str(&row.2)?;
        let display: DisplayPolicy = serde_json::from_str(&row.3)?;
        let battery: BatteryPolicy = serde_json::from_str(&row.4)?;
        let thermal: ThermalPolicy = serde_json::from_str(&row.5)?;

        Ok(PolicyBundle {
            cpu,
            gpu,
            cooling,
            display,
            battery,
            thermal,
        })
    }

    pub fn upsert_profile(&self, profile: &Profile) -> FurinaResult<()> {
        self.with_conn(|conn| {
            let tx = conn.unchecked_transaction()?;
            let builtin_kind_str = profile.builtin_kind.map(|k| match k {
                BuiltInProfileKind::PowerSaver => "power_saver",
                BuiltInProfileKind::Balanced => "balanced",
                BuiltInProfileKind::Performance => "performance",
                BuiltInProfileKind::Custom => "custom",
            });
            let automation_json = serde_json::to_string(&profile.automation_rules)?;

            tx.execute(
                "INSERT INTO profiles (id, name, description, accent_color, icon, is_builtin, builtin_kind, is_favorite, automation_rules_json, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                 ON CONFLICT(id) DO UPDATE SET
                    name = excluded.name,
                    description = excluded.description,
                    accent_color = excluded.accent_color,
                    icon = excluded.icon,
                    is_builtin = excluded.is_builtin,
                    builtin_kind = excluded.builtin_kind,
                    is_favorite = excluded.is_favorite,
                    automation_rules_json = excluded.automation_rules_json,
                    updated_at = excluded.updated_at",
                params![
                    profile.id,
                    profile.name,
                    profile.description,
                    profile.accent_color,
                    profile.icon,
                    if profile.is_builtin { 1 } else { 0 },
                    builtin_kind_str,
                    if profile.is_favorite { 1 } else { 0 },
                    automation_json,
                    profile.created_at,
                    profile.updated_at,
                ],
            )?;

            Self::save_policy_bundle(&tx, &profile.id, "ac", &profile.ac_policy)?;
            Self::save_policy_bundle(&tx, &profile.id, "battery", &profile.battery_policy)?;
            tx.commit()?;
            Ok(())
        })
    }

    fn save_policy_bundle(
        conn: &Connection,
        profile_id: &str,
        power_source: &str,
        policy: &PolicyBundle,
    ) -> FurinaResult<()> {
        conn.execute(
            "INSERT INTO profile_policies (profile_id, power_source, cpu_policy_json, gpu_policy_json, cooling_policy_json, display_policy_json, battery_policy_json, thermal_policy_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(profile_id, power_source) DO UPDATE SET
                cpu_policy_json = excluded.cpu_policy_json,
                gpu_policy_json = excluded.gpu_policy_json,
                cooling_policy_json = excluded.cooling_policy_json,
                display_policy_json = excluded.display_policy_json,
                battery_policy_json = excluded.battery_policy_json,
                thermal_policy_json = excluded.thermal_policy_json",
            params![
                profile_id,
                power_source,
                serde_json::to_string(&policy.cpu)?,
                serde_json::to_string(&policy.gpu)?,
                serde_json::to_string(&policy.cooling)?,
                serde_json::to_string(&policy.display)?,
                serde_json::to_string(&policy.battery)?,
                serde_json::to_string(&policy.thermal)?,
            ],
        )?;
        Ok(())
    }

    pub fn delete_profile(&self, profile_id: &str) -> FurinaResult<()> {
        self.with_conn(|conn| {
            let affected = conn.execute(
                "DELETE FROM profiles WHERE id = ?1 AND is_builtin = 0",
                params![profile_id],
            )?;
            if affected == 0 {
                let exists: Option<i64> = conn
                    .query_row(
                        "SELECT is_builtin FROM profiles WHERE id = ?1",
                        params![profile_id],
                        |row| row.get(0),
                    )
                    .optional()?;
                return match exists {
                    Some(1) => Err(FurinaError::BuiltInProtected(profile_id.to_string())),
                    _ => Err(FurinaError::NotFound(format!("Profile '{profile_id}'"))),
                };
            }
            Ok(())
        })
    }

    fn get_raw_setting(&self, key: &str) -> FurinaResult<Option<String>> {
        self.with_conn(|conn| {
            let val = conn
                .query_row(
                    "SELECT value_json FROM app_settings WHERE key = ?1",
                    params![key],
                    |row| row.get(0),
                )
                .optional()?;
            Ok(val)
        })
    }

    fn set_raw_setting(&self, key: &str, value_json: &str) -> FurinaResult<()> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO app_settings (key, value_json, updated_at)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET
                    value_json = excluded.value_json,
                    updated_at = excluded.updated_at",
                params![key, value_json, Utc::now().to_rfc3339()],
            )?;
            Ok(())
        })
    }

    pub fn get_active_profile_id(&self) -> FurinaResult<Option<String>> {
        match self.get_raw_setting(ACTIVE_PROFILE_KEY)? {
            Some(json) => Ok(Some(serde_json::from_str(&json)?)),
            None => Ok(None),
        }
    }

    pub fn set_active_profile_id(&self, profile_id: &str) -> FurinaResult<()> {
        let json = serde_json::to_string(profile_id)?;
        self.set_raw_setting(ACTIVE_PROFILE_KEY, &json)
    }

    pub fn get_settings(&self) -> FurinaResult<AppSettings> {
        match self.get_raw_setting(APP_SETTINGS_KEY)? {
            Some(json) => Ok(serde_json::from_str(&json)?),
            None => Ok(AppSettings::default()),
        }
    }

    pub fn save_settings(&self, settings: &AppSettings) -> FurinaResult<()> {
        let json = serde_json::to_string(settings)?;
        self.set_raw_setting(APP_SETTINGS_KEY, &json)
    }

    pub fn record_capability_snapshot(
        &self,
        device_fingerprint: &str,
        capabilities: &DeviceCapabilities,
    ) -> FurinaResult<()> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO hardware_capabilities (device_fingerprint, captured_at, capabilities_json)
                 VALUES (?1, ?2, ?3)",
                params![
                    device_fingerprint,
                    Utc::now().to_rfc3339(),
                    serde_json::to_string(capabilities)?
                ],
            )?;
            // Retain only latest 20 snapshots
            conn.execute(
                "DELETE FROM hardware_capabilities WHERE id NOT IN (
                    SELECT id FROM hardware_capabilities ORDER BY id DESC LIMIT 20
                )",
                [],
            )?;
            Ok(())
        })
    }

    pub fn record_action(&self, record: &ActionRecord<'_>) -> FurinaResult<()> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO action_history (timestamp, action, requested_value, applied_value, provider, status, message, profile_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    Utc::now().to_rfc3339(),
                    record.action,
                    record.requested_value,
                    record.applied_value,
                    record.provider,
                    record.status,
                    record.message,
                    record.profile_id
                ],
            )?;
            conn.execute(
                "DELETE FROM action_history WHERE id NOT IN (
                    SELECT id FROM action_history ORDER BY id DESC LIMIT 200
                )",
                [],
            )?;
            Ok(())
        })
    }

    pub fn list_action_history(&self, limit: usize) -> FurinaResult<Vec<ActionHistoryEntry>> {
        let clamped_limit = limit.clamp(1, 200) as i64;
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, timestamp, action, requested_value, applied_value, provider, status, message, profile_id
                 FROM action_history
                 ORDER BY id DESC
                 LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![clamped_limit], |row| {
                Ok(ActionHistoryEntry {
                    id: row.get(0)?,
                    timestamp: row.get(1)?,
                    action: row.get(2)?,
                    requested_value: row.get(3)?,
                    applied_value: row.get(4)?,
                    provider: row.get(5)?,
                    status: row.get(6)?,
                    message: row.get(7)?,
                    profile_id: row.get(8)?,
                })
            })?;
            let mut list = Vec::new();
            for row in rows {
                list.push(row?);
            }
            Ok(list)
        })
    }

    pub fn append_telemetry_sample(
        &self,
        point: &TelemetryHistoryPoint,
        retention_limit: usize,
    ) -> FurinaResult<()> {
        let keep = retention_limit.clamp(10, 360) as i64;
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO telemetry_samples (timestamp, cpu_temp_c, gpu_temp_c, cpu_power_watts, gpu_power_watts, cpu_usage_percent, gpu_usage_percent)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    point.timestamp,
                    point.cpu_temp_c,
                    point.gpu_temp_c,
                    point.cpu_power_watts,
                    point.gpu_power_watts,
                    point.cpu_usage_percent,
                    point.gpu_usage_percent
                ],
            )?;
            conn.execute(
                "DELETE FROM telemetry_samples WHERE id NOT IN (
                    SELECT id FROM telemetry_samples ORDER BY id DESC LIMIT ?1
                )",
                params![keep],
            )?;
            Ok(())
        })
    }

    pub fn list_telemetry_history(&self, limit: usize) -> FurinaResult<Vec<TelemetryHistoryPoint>> {
        let clamped_limit = limit.clamp(1, 360) as i64;
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT timestamp, cpu_temp_c, gpu_temp_c, cpu_power_watts, gpu_power_watts, cpu_usage_percent, gpu_usage_percent
                 FROM (
                    SELECT * FROM telemetry_samples ORDER BY id DESC LIMIT ?1
                 ) sub
                 ORDER BY id ASC",
            )?;
            let rows = stmt.query_map(params![clamped_limit], |row| {
                Ok(TelemetryHistoryPoint {
                    timestamp: row.get(0)?,
                    cpu_temp_c: row.get(1)?,
                    gpu_temp_c: row.get(2)?,
                    cpu_power_watts: row.get(3)?,
                    gpu_power_watts: row.get(4)?,
                    cpu_usage_percent: row.get(5)?,
                    gpu_usage_percent: row.get(6)?,
                })
            })?;
            let mut list = Vec::new();
            for row in rows {
                list.push(row?);
            }
            Ok(list)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeds_four_builtin_profiles_and_schema_version() {
        let db = Database::open_in_memory().expect("in-memory db");
        assert_eq!(db.schema_version().expect("version"), 1);
        let profiles = db.list_profiles().expect("profiles");
        assert_eq!(profiles.len(), 4);
        assert_eq!(
            db.get_active_profile_id().expect("active"),
            Some("builtin-balanced".to_string())
        );
    }

    #[test]
    fn protects_builtin_profiles_from_deletion() {
        let db = Database::open_in_memory().expect("in-memory db");
        let err = db
            .delete_profile("builtin-balanced")
            .expect_err("builtin delete must fail");
        assert!(matches!(err, FurinaError::BuiltInProtected(_)));
    }

    #[test]
    fn preserves_separate_ac_and_battery_policies() {
        let db = Database::open_in_memory().expect("in-memory db");
        let balanced = db
            .get_profile("builtin-balanced")
            .expect("query")
            .expect("balanced exists");
        assert_ne!(
            balanced.ac_policy.display.internal_brightness_percent,
            balanced.battery_policy.display.internal_brightness_percent
        );
    }
}
