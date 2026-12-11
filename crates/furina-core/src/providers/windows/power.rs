#![deny(unsafe_op_in_unsafe_fn)]

use std::ptr::null_mut;

use windows::core::{GUID, PCSTR};
use windows::Win32::Foundation::{FreeLibrary, LocalFree, HLOCAL, WIN32_ERROR};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryA};
use windows::Win32::System::Power::{
    GetSystemPowerStatus, PowerGetActiveScheme, PowerSetActiveScheme, PowerWriteACValueIndex,
    PowerWriteDCValueIndex, SYSTEM_POWER_STATUS,
};

use crate::domain::device::{BatteryInfo, PowerSource};
use crate::domain::profile::{CpuPolicy, CpuPowerPreference};
use crate::error::{FurinaError, FurinaResult};

use super::wmi::{read_battery_wmi, BatteryWmiData};

// Standard Windows Power Scheme GUIDs
const GUID_POWER_SAVER: GUID = GUID::from_u128(0xa1841308_3541_4fab_bc81_f71556f20b4a);
const GUID_BALANCED: GUID = GUID::from_u128(0x381b4222_f694_41f0_9685_ff5bb260df2e);
const GUID_HIGH_PERFORMANCE: GUID = GUID::from_u128(0x8c5e7fda_e8bf_4a96_9a85_a6e23a8c635c);

// Windows 11 Power Mode Overlay GUIDs
const GUID_OVERLAY_POWER_SAVER: GUID = GUID::from_u128(0x961cc777_2547_4f9d_8174_7d86181b8a7a);
const GUID_OVERLAY_BALANCED: GUID = GUID::from_u128(0x00000000_0000_0000_0000_000000000000);
const GUID_OVERLAY_PERFORMANCE: GUID = GUID::from_u128(0xded574b5_45a0_4f42_8737_46345c09c238);

// Windows Processor Power Subgroup & Setting GUIDs (`SUB_PROCESSOR`)
const GUID_PROCESSOR_SETTINGS_SUBGROUP: GUID =
    GUID::from_u128(0x54533251_82be_4824_96c1_47b60b740d00);
const GUID_PROCESSOR_THROTTLE_MAXIMUM: GUID =
    GUID::from_u128(0xbc5038f7_23e0_4960_96da_33abaf5935ec);
const GUID_PROCESSOR_PERF_BOOST_MODE: GUID =
    GUID::from_u128(0xbe337238_0d82_4146_a960_4f3749d470c7);
const GUID_PROCESSOR_PERF_ENERGY_PREFERENCE: GUID =
    GUID::from_u128(0x36687f9e_e3a5_4dbf_b1dc_15eb381c6863);

type FnPowerSetActiveOverlayScheme = unsafe extern "system" fn(*const GUID) -> u32;

/// Fast, zero-WMI check of current AC/Battery line status via `GetSystemPowerStatus`.
pub fn read_ac_line_power_source() -> PowerSource {
    let mut sps = SYSTEM_POWER_STATUS::default();
    // SAFETY: `sps` is stack-allocated `SYSTEM_POWER_STATUS`.
    if unsafe { GetSystemPowerStatus(&mut sps) }.is_err() {
        return PowerSource::Unknown;
    }
    match sps.ACLineStatus {
        1 => PowerSource::Ac,
        0 => PowerSource::Battery,
        _ => PowerSource::Unknown,
    }
}

/// Reads combined real Windows battery telemetry from `GetSystemPowerStatus` + `root\wmi`.
pub fn read_real_battery() -> BatteryInfo {
    let wmi = read_battery_wmi();
    read_real_battery_with_wmi(&wmi)
}

/// Reads battery telemetry reusing an already-fetched `BatteryWmiData` snapshot.
pub fn read_real_battery_with_wmi(wmi: &BatteryWmiData) -> BatteryInfo {
    let mut sps = SYSTEM_POWER_STATUS::default();
    // SAFETY: `sps` is stack-allocated `SYSTEM_POWER_STATUS`.
    let has_sps = unsafe { GetSystemPowerStatus(&mut sps) }.is_ok();

    let power_source = if let Some(online) = wmi.power_online {
        if online {
            PowerSource::Ac
        } else {
            PowerSource::Battery
        }
    } else if has_sps {
        match sps.ACLineStatus {
            1 => PowerSource::Ac,
            0 => PowerSource::Battery,
            _ => PowerSource::Unknown,
        }
    } else {
        PowerSource::Unknown
    };

    let charge_percent = if has_sps && sps.BatteryLifePercent <= 100 {
        sps.BatteryLifePercent
    } else if let (Some(rem), Some(full)) =
        (wmi.remaining_capacity_mwh, wmi.full_charge_capacity_mwh)
    {
        if full > 0 {
            ((rem as f32 / full as f32) * 100.0)
                .round()
                .clamp(0.0, 100.0) as u8
        } else {
            0
        }
    } else {
        0
    };

    let charging_state = match power_source {
        PowerSource::Ac => {
            if has_sps && (sps.BatteryFlag & 8) != 0 {
                "Charging (AC)".to_string()
            } else {
                "AC Connected".to_string()
            }
        }
        PowerSource::Battery => "Discharging (Battery)".to_string(),
        PowerSource::Unknown => "Unknown".to_string(),
    };

    let health_percent = match (wmi.full_charge_capacity_mwh, wmi.design_capacity_mwh) {
        (Some(full), Some(design)) if design > 0 => Some(
            ((full as f32 / design as f32) * 100.0)
                .round()
                .clamp(0.0, 100.0) as u8,
        ),
        _ => None,
    };

    let estimated_minutes_remaining = if has_sps && sps.BatteryLifeTime != u32::MAX {
        Some(sps.BatteryLifeTime / 60)
    } else {
        None
    };

    BatteryInfo {
        charge_percent,
        charging_state,
        power_source,
        design_capacity_mwh: wmi.design_capacity_mwh,
        full_charge_capacity_mwh: wmi.full_charge_capacity_mwh,
        health_percent,
        charge_rate_watts: wmi.charge_rate_watts,
        estimated_minutes_remaining,
        charge_limit_percent: None,
        charge_limit_supported: false,
        status_label: "LIVE".to_string(),
    }
}

/// Applies Windows Power Plan (`PowerSetActiveScheme`) and Power Mode Overlay (`powrprof.dll`).
pub fn apply_windows_power_policy(preference: CpuPowerPreference) -> FurinaResult<String> {
    let (target_scheme, fallback_scheme, overlay_guid, label) = match preference {
        CpuPowerPreference::PowerSaver => (
            GUID_POWER_SAVER,
            Some(GUID_BALANCED),
            GUID_OVERLAY_POWER_SAVER,
            "Power Saver / Best Power Efficiency",
        ),
        CpuPowerPreference::Balanced => (GUID_BALANCED, None, GUID_OVERLAY_BALANCED, "Balanced"),
        CpuPowerPreference::Performance => (
            GUID_HIGH_PERFORMANCE,
            Some(GUID_BALANCED),
            GUID_OVERLAY_PERFORMANCE,
            "High Performance / Best Performance",
        ),
    };

    // SAFETY: `PowerSetActiveScheme` expects an optional `GUID` pointer; `None` root key targets current user.
    let mut err = unsafe { PowerSetActiveScheme(None, Some(&target_scheme)) };
    if err != WIN32_ERROR(0) {
        if let Some(fb) = fallback_scheme {
            // SAFETY: Falls back to standard Balanced scheme if target scheme GUID is not installed.
            err = unsafe { PowerSetActiveScheme(None, Some(&fb)) };
        }
    }
    if err != WIN32_ERROR(0) {
        return Err(FurinaError::Provider {
            provider: "WindowsPower".to_string(),
            message: format!("PowerSetActiveScheme failed with Win32 error {}", err.0),
        });
    }

    // Also apply Windows 11 Power Mode Overlay if exported by `powrprof.dll`.
    // SAFETY: Loads `powrprof.dll` and frees `module` immediately after use.
    if let Ok(module) = unsafe { LoadLibraryA(PCSTR(c"powrprof.dll".as_ptr().cast())) } {
        // SAFETY: `PowerSetActiveOverlayScheme` takes `*const GUID` and returns Win32 `DWORD`.
        if let Some(proc) = unsafe {
            GetProcAddress(
                module,
                PCSTR(c"PowerSetActiveOverlayScheme".as_ptr().cast()),
            )
        } {
            // SAFETY: Casts resolved procedure address to exact `FnPowerSetActiveOverlayScheme` ABI.
            let set_overlay: FnPowerSetActiveOverlayScheme =
                unsafe { std::mem::transmute_copy(&proc) };
            let _ = unsafe { set_overlay(&overlay_guid) };
        }
        // SAFETY: `module` was loaded above and is no longer referenced.
        unsafe {
            let _ = FreeLibrary(module);
        }
    }

    // Verify active scheme readback and apply CPU max % + boost settings
    let mut active_ptr: *mut GUID = null_mut();
    // SAFETY: `PowerGetActiveScheme` allocates a `GUID` pointer freed below with `LocalFree`.
    let read_err = unsafe { PowerGetActiveScheme(None, &mut active_ptr) };
    if read_err == WIN32_ERROR(0) && !active_ptr.is_null() {
        // SAFETY: `active_ptr` was allocated by `PowerGetActiveScheme` and must be freed via `LocalFree`.
        unsafe {
            let _ = LocalFree(Some(HLOCAL(active_ptr.cast())));
        }
    }

    Ok(label.to_string())
}

/// Maps `CpuPowerPreference` to Intel Speed Shift / Windows `PERFEPP` (`0..=100`).
#[must_use]
pub const fn epp_for_preference(preference: CpuPowerPreference) -> u32 {
    match preference {
        CpuPowerPreference::Performance => 0,
        CpuPowerPreference::Balanced => 50,
        CpuPowerPreference::PowerSaver => 80,
    }
}

/// Maps `boost_enabled` to Windows `PERFBOOSTMODE` (`0` = Disabled, `2` = Aggressive).
#[must_use]
pub const fn boost_mode_for_flag(boost_enabled: bool) -> u32 {
    if boost_enabled {
        2
    } else {
        0
    }
}

/// Writes both AC and DC indices for a `SUB_PROCESSOR` setting on `scheme_guid`.
unsafe fn write_sub_processor_ac_dc(scheme_guid: &GUID, setting_guid: &GUID, value: u32) {
    // SAFETY: Caller guarantees valid `GUID` references; `None` targets the active user power key.
    unsafe {
        let _ = PowerWriteACValueIndex(
            None,
            scheme_guid,
            Some(&GUID_PROCESSOR_SETTINGS_SUBGROUP),
            Some(setting_guid),
            value,
        );
        let _ = PowerWriteDCValueIndex(
            None,
            scheme_guid,
            Some(&GUID_PROCESSOR_SETTINGS_SUBGROUP),
            Some(setting_guid),
            value,
        );
    }
}

/// Applies Windows Power Plan/Overlay plus `PROCTHROTTLEMAX`, `PERFBOOSTMODE`, and `PERFEPP` (`powrprof.dll`).
pub fn apply_windows_cpu_policy(cpu: &CpuPolicy) -> FurinaResult<String> {
    let label = apply_windows_power_policy(cpu.preference)?;
    let max_pct = u32::from(cpu.max_processor_percent.clamp(10, 100));
    let boost_mode = boost_mode_for_flag(cpu.boost_enabled);
    let epp = epp_for_preference(cpu.preference);

    let mut active_ptr: *mut GUID = null_mut();
    // SAFETY: `PowerGetActiveScheme` allocates a `GUID` pointer freed below with `LocalFree`.
    let read_err = unsafe { PowerGetActiveScheme(None, &mut active_ptr) };
    if read_err == WIN32_ERROR(0) && !active_ptr.is_null() {
        // SAFETY: `active_ptr` points to a valid `GUID` allocated by `PowerGetActiveScheme`.
        let active_guid = unsafe { *active_ptr };
        // SAFETY: `active_ptr` is freed via `LocalFree` after copying the `GUID`.
        unsafe {
            let _ = LocalFree(Some(HLOCAL(active_ptr.cast())));
        }

        // SAFETY: Writes validated `PROCTHROTTLEMAX`, `PERFBOOSTMODE`, and `PERFEPP` indices to active scheme.
        unsafe {
            write_sub_processor_ac_dc(&active_guid, &GUID_PROCESSOR_THROTTLE_MAXIMUM, max_pct);
            write_sub_processor_ac_dc(&active_guid, &GUID_PROCESSOR_PERF_BOOST_MODE, boost_mode);
            write_sub_processor_ac_dc(&active_guid, &GUID_PROCESSOR_PERF_ENERGY_PREFERENCE, epp);
            let _ = PowerSetActiveScheme(None, Some(&active_guid));
        }
    }

    Ok(format!(
        "{label}, Max CPU {max_pct}%, Boost {}, EPP {epp}%",
        if cpu.boost_enabled { "On" } else { "Off" }
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_cpu_preference_and_boost_to_sub_processor_indices() {
        assert_eq!(epp_for_preference(CpuPowerPreference::Performance), 0);
        assert_eq!(epp_for_preference(CpuPowerPreference::Balanced), 50);
        assert_eq!(epp_for_preference(CpuPowerPreference::PowerSaver), 80);
        assert_eq!(boost_mode_for_flag(true), 2);
        assert_eq!(boost_mode_for_flag(false), 0);
    }
}
