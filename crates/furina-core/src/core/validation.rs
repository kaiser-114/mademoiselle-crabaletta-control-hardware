use crate::domain::profile::{PolicyBundle, ProfileInput};
use crate::domain::settings::AppSettings;
use crate::error::{FurinaError, FurinaResult};

/// Validates brightness percentage (0..=100).
pub fn validate_brightness(value: u8) -> FurinaResult<u8> {
    if value > 100 {
        return Err(FurinaError::Validation(format!(
            "Brightness {value}% must be between 0% and 100%"
        )));
    }
    Ok(value)
}

/// Validates hex color format `#RRGGBB`.
pub fn validate_hex_color(color: &str) -> FurinaResult<String> {
    let trimmed = color.trim();
    let valid = trimmed.len() == 7
        && trimmed.starts_with('#')
        && trimmed[1..].chars().all(|c| c.is_ascii_hexdigit());
    if !valid {
        return Err(FurinaError::Validation(
            "Accent color must be a 6-digit hex color like #66B8FF".to_string(),
        ));
    }
    Ok(trimmed.to_uppercase())
}

/// Validates a policy bundle before saving or applying.
pub fn validate_policy_bundle(bundle: &PolicyBundle, label: &str) -> FurinaResult<()> {
    if bundle.cpu.max_processor_percent < 10 || bundle.cpu.max_processor_percent > 100 {
        return Err(FurinaError::Validation(format!(
            "{label} CPU max processor state must be between 10% and 100%"
        )));
    }
    if let Some(limit) = bundle.cpu.soft_power_limit_watts {
        if !(5..=120).contains(&limit) {
            return Err(FurinaError::Validation(format!(
                "{label} CPU soft power limit ({limit}W) must be between 5W and 120W"
            )));
        }
    }
    if let Some(limit) = bundle.gpu.soft_power_limit_watts {
        if !(10..=140).contains(&limit) {
            return Err(FurinaError::Validation(format!(
                "{label} GPU soft power limit ({limit}W) must be between 10W and 140W"
            )));
        }
    }
    validate_brightness(bundle.display.internal_brightness_percent)?;
    if let Some(charge_limit) = bundle.battery.charge_limit_percent {
        if !(50..=100).contains(&charge_limit) {
            return Err(FurinaError::Validation(format!(
                "{label} battery charge limit ({charge_limit}%) must be between 50% and 100%"
            )));
        }
    }
    if !(55..=95).contains(&bundle.thermal.soft_temp_target_c) {
        return Err(FurinaError::Validation(format!(
            "{label} soft thermal target ({}°C) must be between 55°C and 95°C",
            bundle.thermal.soft_temp_target_c
        )));
    }
    Ok(())
}

/// Validates user-submitted profile creation/update payload.
pub fn validate_profile_input(input: &ProfileInput) -> FurinaResult<ProfileInput> {
    let name = input.name.trim().to_string();
    if name.is_empty() || name.len() > 48 {
        return Err(FurinaError::Validation(
            "Profile name must be 1–48 characters".to_string(),
        ));
    }
    let description = input.description.trim().to_string();
    if description.len() > 240 {
        return Err(FurinaError::Validation(
            "Profile description cannot exceed 240 characters".to_string(),
        ));
    }
    let accent_color = validate_hex_color(&input.accent_color)?;
    let icon = input.icon.trim().to_string();
    if icon.is_empty() || icon.len() > 32 {
        return Err(FurinaError::Validation(
            "Profile icon identifier must be 1–32 characters".to_string(),
        ));
    }

    validate_policy_bundle(&input.ac_policy, "AC")?;
    validate_policy_bundle(&input.battery_policy, "Battery")?;

    Ok(ProfileInput {
        name,
        description,
        accent_color,
        icon,
        is_favorite: input.is_favorite,
        ac_policy: input.ac_policy.clone(),
        battery_policy: input.battery_policy.clone(),
        automation_rules: input.automation_rules.clone(),
    })
}

/// Validates application settings payload.
pub fn validate_settings(settings: &AppSettings) -> FurinaResult<AppSettings> {
    if !(500..=10_000).contains(&settings.polling_interval_ms) {
        return Err(FurinaError::Validation(
            "Polling interval must be between 500 ms and 10000 ms".to_string(),
        ));
    }
    if !(15..=360).contains(&settings.graph_retention_points) {
        return Err(FurinaError::Validation(
            "Graph retention must be between 15 and 360 samples".to_string(),
        ));
    }
    let level = settings.log_level.trim().to_lowercase();
    if !matches!(
        level.as_str(),
        "error" | "warn" | "info" | "debug" | "trace"
    ) {
        return Err(FurinaError::Validation(
            "Log level must be one of error, warn, info, debug, trace".to_string(),
        ));
    }
    if !(5..=60).contains(&settings.safe_reserve_watts) {
        return Err(FurinaError::Validation(
            "Power budget reserve margin must be between 5W and 60W".to_string(),
        ));
    }
    Ok(AppSettings {
        log_level: level,
        ..settings.clone()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::profile::builtin_profile_templates;

    #[test]
    fn rejects_invalid_brightness_and_empty_name() {
        assert!(validate_brightness(101).is_err());
        let mut base = builtin_profile_templates("2026-01-01T00:00:00Z")
            .into_iter()
            .next()
            .expect("template");
        let err = validate_profile_input(&ProfileInput {
            name: "   ".to_string(),
            description: base.description.clone(),
            accent_color: "#66B8FF".to_string(),
            icon: "zap".to_string(),
            is_favorite: false,
            ac_policy: base.ac_policy.clone(),
            battery_policy: base.battery_policy.clone(),
            automation_rules: base.automation_rules.clone(),
        })
        .expect_err("empty name must fail");
        assert!(matches!(err, FurinaError::Validation(_)));

        base.ac_policy.thermal.soft_temp_target_c = 110;
        assert!(validate_policy_bundle(&base.ac_policy, "AC").is_err());
    }
}
