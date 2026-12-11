use serde::{Deserialize, Serialize};

/// Application preferences persisted locally in SQLite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub start_with_windows: bool,
    pub minimize_to_tray: bool,
    pub start_minimized: bool,
    pub polling_interval_ms: u64,
    pub graph_retention_points: usize,
    pub log_level: String,
    pub show_demo_banner: bool,
    pub safe_reserve_watts: u16,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            start_with_windows: false,
            minimize_to_tray: true,
            start_minimized: false,
            polling_interval_ms: 1500,
            graph_retention_points: 60,
            log_level: "info".to_string(),
            show_demo_banner: true,
            safe_reserve_watts: 15,
        }
    }
}
