#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use furina_core::core::state::AppState;
use furina_core::domain::capability::CapabilityStatus;
use furina_core::domain::device::PowerSource;
use furina_core::domain::profile::{CpuPowerPreference, ProfileInput};
use furina_core::domain::settings::AppSettings;
use furina_core::domain::telemetry::TelemetrySnapshot;
use furina_core::storage::Database;
use slint::{
    CloseRequestResponse, ComponentHandle, Model, ModelRc, PhysicalPosition, VecModel, Weak,
};

slint::include_modules!();

#[derive(Default)]
struct VisibilityGate {
    dashboard_visible: bool,
    quick_panel_visible: bool,
    shutting_down: bool,
}

impl VisibilityGate {
    fn should_poll(&self) -> bool {
        !self.shutting_down && (self.dashboard_visible || self.quick_panel_visible)
    }
}

fn default_db_path() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("com.furina.controlcenter").join("furina.db")
}

fn pref_to_idx(pref: CpuPowerPreference) -> i32 {
    match pref {
        CpuPowerPreference::PowerSaver => 0,
        CpuPowerPreference::Balanced => 1,
        CpuPowerPreference::Performance => 2,
    }
}

fn idx_to_pref(idx: i32) -> CpuPowerPreference {
    match idx {
        0 => CpuPowerPreference::PowerSaver,
        2 => CpuPowerPreference::Performance,
        _ => CpuPowerPreference::Balanced,
    }
}

fn status_label(status: CapabilityStatus) -> &'static str {
    match status {
        CapabilityStatus::Supported => "SUPPORTED",
        CapabilityStatus::Unsupported => "UNSUPPORTED",
        CapabilityStatus::Unknown => "UNKNOWN",
        CapabilityStatus::PermissionRequired => "PERMISSION",
        CapabilityStatus::Error => "ERROR",
        CapabilityStatus::Mock => "DEMO",
    }
}

fn format_opt(val: Option<f32>, unit: &str, decimals: usize) -> String {
    match val {
        Some(v) => format!("{v:.decimals$} {unit}"),
        None => "Not available".to_string(),
    }
}

#[cfg(windows)]
fn trim_working_set() {
    use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
    // SAFETY: `GetCurrentProcess()` returns the pseudo-handle for the current process,
    // and passing `usize::MAX` for min/max asks Windows to trim inactive working set pages.
    unsafe {
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

#[cfg(not(windows))]
fn trim_working_set() {}

#[cfg(windows)]
fn acquire_single_instance_or_focus() -> Option<windows::Win32::Foundation::HANDLE> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE,
    };

    let mutex_name: Vec<u16> = "Local\\FurinaControlCenterInstance\0"
        .encode_utf16()
        .collect();
    // SAFETY: `mutex_name` is NUL-terminated UTF-16.
    let handle = unsafe { CreateMutexW(None, false, PCWSTR(mutex_name.as_ptr())) }.ok()?;
    // SAFETY: `GetLastError` inspects the result of `CreateMutexW` on this thread.
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        let title: Vec<u16> = "Mademoiselle Crabaletta Control Hardware\0"
            .encode_utf16()
            .collect();
        // SAFETY: `title` is NUL-terminated UTF-16; `FindWindowW` returns null or existing HWND.
        if let Ok(hwnd) = unsafe { FindWindowW(None, PCWSTR(title.as_ptr())) } {
            if !hwnd.0.is_null() {
                // SAFETY: `hwnd` is a valid top-level window handle returned by `FindWindowW`.
                unsafe {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                    let _ = SetForegroundWindow(hwnd);
                }
            }
        }
        None
    } else {
        Some(handle)
    }
}

#[cfg(windows)]
fn position_near_bottom_right(window: &QuickPanelWindow) {
    use windows::Win32::Foundation::{POINT, RECT};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
    };

    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `MonitorFromPoint` returns primary monitor handle; `info.cbSize` is initialized.
    let hmon = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
    // SAFETY: `info` points to stack-allocated `MONITORINFO` with `cbSize` set.
    if unsafe { GetMonitorInfoW(hmon, &mut info) }.as_bool() {
        let work: RECT = info.rcWork;
        let size = window.window().size();
        let x = (work.right - size.width as i32 - 14).max(work.left);
        let y = (work.bottom - size.height as i32 - 14).max(work.top);
        window.window().set_position(PhysicalPosition::new(x, y));
    }
}

#[derive(Clone, Default)]
struct WeakUiRefs {
    qp: Option<Weak<QuickPanelWindow>>,
    dash: Option<Weak<DashboardWindow>>,
}

#[derive(Clone)]
struct UiHandles {
    tray: Weak<FurinaTray>,
    qp: Rc<RefCell<Option<QuickPanelWindow>>>,
    dash: Rc<RefCell<Option<DashboardWindow>>>,
    weak_refs: Arc<Mutex<WeakUiRefs>>,
    gate: Arc<(Mutex<VisibilityGate>, Condvar)>,
    #[cfg(windows)]
    instance_guard: Rc<RefCell<Option<windows::Win32::Foundation::HANDLE>>>,
}

impl UiHandles {
    fn wake_poller(&self, dash_vis: Option<bool>, qp_vis: Option<bool>) {
        let (lock, cvar) = &*self.gate;
        let mut g = lock.lock().expect("visibility lock");
        if let Some(v) = dash_vis {
            g.dashboard_visible = v;
        }
        if let Some(v) = qp_vis {
            g.quick_panel_visible = v;
        }
        cvar.notify_all();
    }
}

fn push_telemetry_to_ui(
    snap: &TelemetrySnapshot,
    settings: &AppSettings,
    qp_opt: Option<&QuickPanelWindow>,
    dash_opt: Option<&DashboardWindow>,
) {
    let power_str = match snap.power_source {
        PowerSource::Ac => "AC",
        PowerSource::Battery => "Battery",
        PowerSource::Unknown => "Unknown",
    };
    let cpu_load = format_opt(snap.cpu_usage_percent.value, "%", 1);
    let gpu_temp = format_opt(snap.gpu_temp_c.value, "°C", 0);
    let bat_pct = format!("{}%", snap.battery.charge_percent);

    let internal_disp = snap.displays.iter().find(|d| d.is_internal);
    let bright_pct = internal_disp
        .and_then(|d| d.brightness_percent)
        .unwrap_or(70) as i32;
    let bright_ok = internal_disp
        .map(|d| d.brightness_controllable)
        .unwrap_or(false);

    if let Some(qp) = qp_opt {
        qp.set_power_source(power_str.into());
        qp.set_cpu_summary(cpu_load.clone().into());
        qp.set_gpu_summary(gpu_temp.clone().into());
        qp.set_battery_summary(bat_pct.clone().into());
        qp.set_brightness_percent(bright_pct);
        qp.set_brightness_controllable(bright_ok);
    }

    if let Some(d) = dash_opt {
        d.set_power_source(power_str.into());
        d.set_cpu_primary(cpu_load.into());
        d.set_cpu_secondary(
            snap.cpu_temp_c
                .value
                .map(|t| format!("{t:.0}°C"))
                .unwrap_or_else(|| "Package temp N/A (user-mode)".to_string())
                .into(),
        );
        d.set_gpu_primary(gpu_temp.into());
        d.set_gpu_secondary(
            format!(
                "{} • {} • {}",
                format_opt(snap.gpu_usage_percent.value, "%", 0),
                format_opt(snap.gpu_clock_mhz.value, "MHz", 0),
                format_opt(snap.gpu_power_watts.value, "W", 1)
            )
            .into(),
        );
        d.set_ram_primary(
            format!(
                "{} / {:.0} GB",
                format_opt(snap.memory_used_gb.value, "GB", 1),
                snap.memory_total_gb
            )
            .into(),
        );
        let cpu_fan = format_opt(snap.fan_cpu_rpm.value, "RPM", 0);
        let gpu_fan = format_opt(snap.fan_gpu_rpm.value, "RPM", 0);
        d.set_fan_secondary(format!("CPU {cpu_fan} • GPU {gpu_fan}").into());
        d.set_fan_cpu_rpm(cpu_fan.into());
        d.set_fan_gpu_rpm(gpu_fan.into());
        d.set_cooling_owner(snap.cooling_control_owner.clone().into());

        d.set_bat_primary(bat_pct.into());
        d.set_bat_secondary(snap.battery.charging_state.clone().into());
        d.set_battery_health_text(
            match (
                snap.battery.health_percent,
                snap.battery.full_charge_capacity_mwh,
                snap.battery.design_capacity_mwh,
            ) {
                (Some(h), Some(full), Some(des)) => format!("{h}% ({full} / {des} mWh)"),
                (_, Some(full), _) => format!("{full} mWh full"),
                _ => "N/A".to_string(),
            }
            .into(),
        );
        d.set_battery_rate_text(format_opt(snap.battery.charge_rate_watts, "W", 1).into());
        d.set_battery_runtime_text(
            snap.battery
                .estimated_minutes_remaining
                .map(|m| format!("Est. {}h {}m", m / 60, m % 60))
                .unwrap_or_else(|| "On AC / Estimating".to_string())
                .into(),
        );
        d.set_power_budget_text(
            format!(
                "Adapter Capacity: {} | Safety Reserve: {} W | Est. Load: {:.1} W",
                snap.adapter_rated_watts
                    .map(|w| format!("{w} W"))
                    .unwrap_or_else(|| "Unknown (Unverified)".to_string()),
                settings.safe_reserve_watts,
                snap.estimated_system_load_watts
            )
            .into(),
        );
        d.set_internal_brightness(bright_pct);
        d.set_internal_brightness_ok(bright_ok);

        let disp_rows: Vec<DisplayRow> = snap
            .displays
            .iter()
            .map(|disp| DisplayRow {
                id: disp.id.clone().into(),
                name: disp.name.clone().into(),
                details: format!(
                    "{} @ {} Hz • {}",
                    disp.resolution, disp.refresh_rate_hz, disp.connection_type
                )
                .into(),
                status: disp.status_label.clone().into(),
                controllable: disp.brightness_controllable,
                brightness: disp.brightness_percent.unwrap_or(0) as i32,
            })
            .collect();
        d.set_displays(ModelRc::new(VecModel::from(disp_rows)));
    }
}

fn sync_full_bootstrap_to_ui(
    app_state: &AppState,
    handles: &UiHandles,
    selected_edit_id: Option<&str>,
) {
    let Ok(boot) = app_state.bootstrap_state() else {
        return;
    };
    let active_name = boot
        .profiles
        .iter()
        .find(|p| p.id == boot.active_profile_id)
        .map(|p| p.name.clone())
        .unwrap_or_else(|| "Balanced".to_string());
    let badge = if boot.device.is_mock { "DEMO" } else { "LIVE" };

    if let Some(t) = handles.tray.upgrade() {
        t.set_active_profile(active_name.clone().into());
        t.set_mode_badge(badge.into());
    }

    let qp_borrow = handles.qp.borrow();
    if let Some(qp) = qp_borrow.as_ref() {
        qp.set_active_profile(active_name.clone().into());
        qp.set_mode_badge(badge.into());
    }

    let dash_borrow = handles.dash.borrow();
    if let Some(d) = dash_borrow.as_ref() {
        d.set_mode_badge(
            if boot.device.is_mock {
                "DEMO MODE"
            } else {
                "LIVE HARDWARE"
            }
            .into(),
        );
        d.set_device_model(boot.device.model.clone().into());
        d.set_device_subtitle(
            format!(
                "{} • {} • BIOS {}",
                boot.device.cpu_name, boot.device.gpu_primary, boot.device.bios_version
            )
            .into(),
        );
        d.set_active_profile_id(boot.active_profile_id.clone().into());
        d.set_active_profile_name(active_name.into());

        d.set_dev_manufacturer(boot.device.manufacturer.clone().into());
        d.set_dev_sku(boot.device.sku.clone().into());
        d.set_dev_bios(boot.device.bios_version.clone().into());
        d.set_dev_cpu(
            format!(
                "{} ({}C / {}T)",
                boot.device.cpu_name, boot.device.cpu_cores, boot.device.cpu_threads
            )
            .into(),
        );
        d.set_dev_gpus(
            format!(
                "{} + {}",
                boot.device.gpu_primary, boot.device.gpu_integrated
            )
            .into(),
        );
        d.set_dev_os(boot.device.os_version.clone().into());

        let cap_rows: Vec<CapabilityRow> = boot
            .capabilities
            .capabilities
            .iter()
            .map(|c| CapabilityRow {
                id: c.id.clone().into(),
                label: c.label.clone().into(),
                status: status_label(c.status).into(),
                reason: c.reason.clone().into(),
            })
            .collect();
        d.set_capabilities(ModelRc::new(VecModel::from(cap_rows)));

        let act_rows: Vec<ActionRow> = boot
            .action_history
            .iter()
            .take(15)
            .map(|a| ActionRow {
                text: format!("{}: {}", a.action, a.requested_value).into(),
                status: a.status.clone().into(),
            })
            .collect();
        d.set_action_history(ModelRc::new(VecModel::from(act_rows)));

        let prof_rows: Vec<ProfileRow> = boot
            .profiles
            .iter()
            .map(|p| ProfileRow {
                id: p.id.clone().into(),
                name: p.name.clone().into(),
                description: p.description.clone().into(),
                is_builtin: p.is_builtin,
                is_active: p.id == boot.active_profile_id,
            })
            .collect();
        d.set_profiles(ModelRc::new(VecModel::from(prof_rows)));

        let target_edit_id = selected_edit_id.unwrap_or(&boot.active_profile_id);
        if let Some(edit_prof) = boot
            .profiles
            .iter()
            .find(|p| p.id == target_edit_id)
            .or_else(|| boot.profiles.first())
        {
            d.set_edit_profile_id(edit_prof.id.clone().into());
            d.set_edit_name(edit_prof.name.clone().into());
            d.set_edit_desc(edit_prof.description.clone().into());
            d.set_edit_is_builtin(edit_prof.is_builtin);
            d.set_edit_ac_brightness(
                edit_prof.ac_policy.display.internal_brightness_percent as i32,
            );
            d.set_edit_bat_brightness(
                edit_prof.battery_policy.display.internal_brightness_percent as i32,
            );
            d.set_edit_ac_cpu_pref(pref_to_idx(edit_prof.ac_policy.cpu.preference));
            d.set_edit_bat_cpu_pref(pref_to_idx(edit_prof.battery_policy.cpu.preference));
            d.set_edit_thermal_target(edit_prof.ac_policy.thermal.soft_temp_target_c as i32);
        }

        d.set_set_autostart(boot.settings.start_with_windows);
        d.set_set_min_tray(boot.settings.minimize_to_tray);
        d.set_set_start_min(boot.settings.start_minimized);
        d.set_set_polling_ms(boot.settings.polling_interval_ms as i32);
        d.set_set_reserve_w(boot.settings.safe_reserve_watts as i32);
        #[cfg(windows)]
        d.set_is_elevated(furina_core::providers::windows::autostart::is_process_elevated());
    }

    push_telemetry_to_ui(
        &boot.telemetry,
        &boot.settings,
        qp_borrow.as_ref(),
        dash_borrow.as_ref(),
    );
}

fn find_profile_id_by_name(app_state: &AppState, name: &str) -> Option<String> {
    app_state
        .profile_engine
        .list_profiles()
        .ok()?
        .into_iter()
        .find(|p| p.name.eq_ignore_ascii_case(name))
        .map(|p| p.id)
}

fn activate_profile_by_id(app_state: &AppState, handles: &UiHandles, profile_id: &str) {
    let msg = match app_state.profile_engine.activate_profile(profile_id) {
        Ok(report) => report.message,
        Err(err) => err.to_string(),
    };
    sync_full_bootstrap_to_ui(app_state, handles, Some(profile_id));
    if let Some(qp) = handles.qp.borrow().as_ref() {
        qp.set_status_note(msg.clone().into());
    }
    if let Some(d) = handles.dash.borrow().as_ref() {
        d.set_status_banner(msg.into());
    }
}

fn trigger_shutdown(app_state: &AppState, handles: &UiHandles) {
    app_state.mark_shutting_down();
    let (lock, cvar) = &*handles.gate;
    if let Ok(mut g) = lock.lock() {
        g.shutting_down = true;
        cvar.notify_all();
    }
    let _ = slint::quit_event_loop();
}

fn ensure_quick_panel(
    app_state: &Arc<AppState>,
    handles: &UiHandles,
) -> Result<(), slint::PlatformError> {
    if handles.qp.borrow().is_some() {
        return Ok(());
    }
    let qp = QuickPanelWindow::new()?;

    {
        let state = app_state.clone();
        let h = handles.clone();
        qp.on_select_profile_name(move |name| {
            if let Some(id) = find_profile_id_by_name(&state, name.as_str()) {
                activate_profile_by_id(&state, &h, &id);
            }
        });
    }
    {
        let state = app_state.clone();
        let h = handles.clone();
        qp.on_set_internal_brightness(move |val| {
            let msg = match state
                .profile_engine
                .set_display_brightness("internal-panel-1", val.clamp(5, 100) as u8)
            {
                Ok(r) => r.message,
                Err(e) => e.to_string(),
            };
            if let Some(q) = h.qp.borrow().as_ref() {
                q.set_status_note(msg.clone().into());
            }
            if let Some(d) = h.dash.borrow().as_ref() {
                d.set_internal_brightness(val);
                d.set_status_banner(msg.into());
            }
        });
    }
    {
        let state = app_state.clone();
        let h = handles.clone();
        qp.on_open_dashboard(move || {
            if let Some(q) = h.qp.borrow().as_ref() {
                let _ = q.hide();
            }
            if ensure_dashboard(&state, &h).is_ok() {
                if let Some(d) = h.dash.borrow().as_ref() {
                    let _ = d.show();
                }
                h.wake_poller(Some(true), Some(false));
            }
        });
    }
    {
        let h = handles.clone();
        qp.on_hide_panel(move || {
            if let Some(q) = h.qp.borrow().as_ref() {
                let _ = q.hide();
            }
            h.wake_poller(None, Some(false));
            trim_working_set();
        });
    }
    {
        let state = app_state.clone();
        let h = handles.clone();
        qp.on_quit_app(move || trigger_shutdown(&state, &h));
    }
    {
        let h = handles.clone();
        qp.window().on_close_requested(move || {
            if let Some(q) = h.qp.borrow().as_ref() {
                let _ = q.hide();
            }
            h.wake_poller(None, Some(false));
            trim_working_set();
            CloseRequestResponse::HideWindow
        });
    }

    if let Ok(mut refs) = handles.weak_refs.lock() {
        refs.qp = Some(qp.as_weak());
    }
    *handles.qp.borrow_mut() = Some(qp);
    sync_full_bootstrap_to_ui(app_state, handles, None);
    Ok(())
}

fn ensure_dashboard(
    app_state: &Arc<AppState>,
    handles: &UiHandles,
) -> Result<(), slint::PlatformError> {
    if handles.dash.borrow().is_some() {
        return Ok(());
    }
    let d = DashboardWindow::new()?;

    {
        let state = app_state.clone();
        let h = handles.clone();
        d.on_select_profile_id(move |id| activate_profile_by_id(&state, &h, id.as_str()));
    }
    {
        let state = app_state.clone();
        let h = handles.clone();
        d.on_select_profile_name(move |name| {
            if let Some(id) = find_profile_id_by_name(&state, name.as_str()) {
                activate_profile_by_id(&state, &h, &id);
            }
        });
    }
    {
        let state = app_state.clone();
        let h = handles.clone();
        d.on_restore_defaults(move || {
            let msg = match state.profile_engine.restore_builtin_defaults() {
                Ok(r) => r.message,
                Err(e) => e.to_string(),
            };
            sync_full_bootstrap_to_ui(&state, &h, None);
            if let Some(dash) = h.dash.borrow().as_ref() {
                dash.set_status_banner(msg.into());
            }
        });
    }
    {
        let state = app_state.clone();
        let h = handles.clone();
        d.on_set_display_brightness(move |id, val| {
            let clamped = if id.as_str() == "internal-panel-1" {
                val.clamp(5, 100) as u8
            } else {
                val.clamp(0, 100) as u8
            };
            let res = state
                .profile_engine
                .set_display_brightness(id.as_str(), clamped);
            let ok = res.is_ok();
            let msg = match res {
                Ok(r) => r.message,
                Err(e) => e.to_string(),
            };
            if id.as_str() == "internal-panel-1" {
                if let Some(q) = h.qp.borrow().as_ref() {
                    q.set_brightness_percent(i32::from(clamped));
                }
            }
            if let Some(dash) = h.dash.borrow().as_ref() {
                if ok {
                    let rows = dash.get_displays();
                    if let Some(vec_model) = rows.as_any().downcast_ref::<VecModel<DisplayRow>>() {
                        for idx in 0..vec_model.row_count() {
                            if let Some(mut row) = vec_model.row_data(idx) {
                                if row.id == id {
                                    row.brightness = i32::from(clamped);
                                    vec_model.set_row_data(idx, row);
                                    break;
                                }
                            }
                        }
                    }
                }
                dash.set_status_banner(msg.into());
            }
        });
    }
    {
        let state = app_state.clone();
        let h = handles.clone();
        d.on_select_edit_profile(move |id| {
            sync_full_bootstrap_to_ui(&state, &h, Some(id.as_str()));
        });
    }
    {
        let state = app_state.clone();
        let h = handles.clone();
        d.on_new_custom_profile(move || {
            let (msg, new_id) = match state
                .profile_engine
                .duplicate_profile("builtin-balanced", None)
            {
                Ok(p) => (format!("Created '{}'.", p.name), Some(p.id)),
                Err(e) => (e.to_string(), None),
            };
            sync_full_bootstrap_to_ui(&state, &h, new_id.as_deref());
            if let Some(dash) = h.dash.borrow().as_ref() {
                dash.set_status_banner(msg.into());
            }
        });
    }
    {
        let state = app_state.clone();
        let h = handles.clone();
        d.on_duplicate_edit_profile(move || {
            let src = h
                .dash
                .borrow()
                .as_ref()
                .map(|dash| dash.get_edit_profile_id().to_string())
                .unwrap_or_default();
            let (msg, new_id) = match state.profile_engine.duplicate_profile(&src, None) {
                Ok(p) => (format!("Duplicated as '{}'.", p.name), Some(p.id)),
                Err(e) => (e.to_string(), None),
            };
            sync_full_bootstrap_to_ui(&state, &h, new_id.as_deref());
            if let Some(dash) = h.dash.borrow().as_ref() {
                dash.set_status_banner(msg.into());
            }
        });
    }
    {
        let state = app_state.clone();
        let h = handles.clone();
        d.on_delete_edit_profile(move || {
            let id = h
                .dash
                .borrow()
                .as_ref()
                .map(|dash| dash.get_edit_profile_id().to_string())
                .unwrap_or_default();
            let msg = match state.profile_engine.delete_profile(&id) {
                Ok(()) => "Deleted custom profile.".to_string(),
                Err(e) => e.to_string(),
            };
            sync_full_bootstrap_to_ui(&state, &h, None);
            if let Some(dash) = h.dash.borrow().as_ref() {
                dash.set_status_banner(msg.into());
            }
        });
    }
    {
        let state = app_state.clone();
        let h = handles.clone();
        d.on_save_edit_profile(move || {
            let (id, name, desc, ac_b, bat_b, ac_p, bat_p, therm) = {
                let b = h.dash.borrow();
                let Some(dash) = b.as_ref() else { return };
                (
                    dash.get_edit_profile_id().to_string(),
                    dash.get_edit_name().to_string(),
                    dash.get_edit_desc().to_string(),
                    dash.get_edit_ac_brightness().clamp(5, 100) as u8,
                    dash.get_edit_bat_brightness().clamp(5, 100) as u8,
                    idx_to_pref(dash.get_edit_ac_cpu_pref()),
                    idx_to_pref(dash.get_edit_bat_cpu_pref()),
                    dash.get_edit_thermal_target().clamp(60, 95) as u8,
                )
            };
            let Ok(Some(existing)) = state.db.get_profile(&id) else {
                return;
            };
            let mut ac = existing.ac_policy.clone();
            let mut bat = existing.battery_policy.clone();
            ac.cpu.preference = ac_p;
            bat.cpu.preference = bat_p;
            ac.display.internal_brightness_percent = ac_b;
            bat.display.internal_brightness_percent = bat_b;
            ac.thermal.soft_temp_target_c = therm;
            bat.thermal.soft_temp_target_c = therm;

            let msg = match state.profile_engine.update_profile(
                &id,
                ProfileInput {
                    name,
                    description: desc,
                    accent_color: existing.accent_color,
                    icon: existing.icon,
                    is_favorite: existing.is_favorite,
                    ac_policy: ac,
                    battery_policy: bat,
                    automation_rules: existing.automation_rules,
                },
            ) {
                Ok(p) => format!("Saved profile '{}'.", p.name),
                Err(e) => e.to_string(),
            };
            sync_full_bootstrap_to_ui(&state, &h, Some(&id));
            if let Some(dash) = h.dash.borrow().as_ref() {
                dash.set_status_banner(msg.into());
            }
        });
    }
    {
        let state = app_state.clone();
        let h = handles.clone();
        d.on_save_settings(move || {
            let (auto, min_t, start_m, poll_ms, res_w) = {
                let b = h.dash.borrow();
                let Some(dash) = b.as_ref() else { return };
                (
                    dash.get_set_autostart(),
                    dash.get_set_min_tray(),
                    dash.get_set_start_min(),
                    dash.get_set_polling_ms().clamp(500, 10_000) as u64,
                    dash.get_set_reserve_w().clamp(5, 60) as u16,
                )
            };
            let mut current = state.db.get_settings().unwrap_or_default();
            current.start_with_windows = auto;
            current.minimize_to_tray = min_t;
            current.start_minimized = start_m;
            current.polling_interval_ms = poll_ms;
            current.safe_reserve_watts = res_w;
            let msg = match state.update_settings(current) {
                Ok(_) => "Settings saved to SQLite & Windows startup.".to_string(),
                Err(e) => e.to_string(),
            };
            sync_full_bootstrap_to_ui(&state, &h, None);
            if let Some(dash) = h.dash.borrow().as_ref() {
                dash.set_status_banner(msg.into());
            }
        });
    }
    {
        let h = handles.clone();
        d.on_relaunch_as_admin(move || {
            #[cfg(windows)]
            {
                if let Some(handle) = h.instance_guard.borrow_mut().take() {
                    // SAFETY: `handle` is a valid mutex handle owned by this process.
                    unsafe {
                        let _ = windows::Win32::Foundation::CloseHandle(handle);
                    }
                }
                match furina_core::providers::windows::autostart::relaunch_as_admin() {
                    Ok(()) => {
                        {
                            let (lock, cvar) = &*h.gate;
                            let mut g = lock.lock().expect("visibility lock");
                            g.shutting_down = true;
                            cvar.notify_all();
                        }
                        let _ = slint::quit_event_loop();
                    }
                    Err(err) => {
                        *h.instance_guard.borrow_mut() = acquire_single_instance_or_focus();
                        if let Some(dash) = h.dash.borrow().as_ref() {
                            dash.set_status_banner(err.to_string().into());
                        }
                    }
                }
            }
        });
    }
    {
        let h = handles.clone();
        d.on_hide_to_tray(move || {
            if let Some(dash) = h.dash.borrow().as_ref() {
                let _ = dash.hide();
            }
            h.wake_poller(Some(false), None);
            trim_working_set();
        });
    }
    {
        let state = app_state.clone();
        let h = handles.clone();
        d.window().on_close_requested(move || {
            let min_to_tray = state
                .db
                .get_settings()
                .map(|s| s.minimize_to_tray)
                .unwrap_or(true);
            if min_to_tray {
                if let Some(dash) = h.dash.borrow().as_ref() {
                    let _ = dash.hide();
                }
                h.wake_poller(Some(false), None);
                trim_working_set();
            } else {
                trigger_shutdown(&state, &h);
            }
            CloseRequestResponse::HideWindow
        });
    }

    if let Ok(mut refs) = handles.weak_refs.lock() {
        refs.dash = Some(d.as_weak());
    }
    *handles.dash.borrow_mut() = Some(d);
    sync_full_bootstrap_to_ui(app_state, handles, None);
    Ok(())
}

fn main() -> Result<(), slint::PlatformError> {
    #[cfg(windows)]
    let instance_guard = match acquire_single_instance_or_focus() {
        Some(h) => h,
        None => return Ok(()),
    };

    let args: Vec<String> = std::env::args().collect();
    let use_mock = args.iter().any(|a| a == "--mock");
    let start_quick_panel = args.iter().any(|a| a == "--quick-panel");
    let force_minimized = args
        .iter()
        .any(|a| a == "--minimized" || a == "--tray-only");

    let db = Arc::new(Database::open(&default_db_path()).expect("Failed to open SQLite database"));
    let app_state = Arc::new(
        if use_mock {
            AppState::initialize_mock(db)
        } else {
            AppState::initialize_real(db)
        }
        .expect("Failed to initialize Furina core"),
    );

    let start_minimized_pref = app_state
        .db
        .get_settings()
        .map(|s| s.start_minimized)
        .unwrap_or(false);
    let show_dashboard_on_start = !force_minimized && !start_minimized_pref && !start_quick_panel;
    let show_quick_panel_on_start = start_quick_panel && !force_minimized;

    let gate = Arc::new((
        Mutex::new(VisibilityGate {
            dashboard_visible: show_dashboard_on_start,
            quick_panel_visible: show_quick_panel_on_start,
            shutting_down: false,
        }),
        Condvar::new(),
    ));

    let tray = FurinaTray::new()?;
    let active_name = app_state
        .profile_engine
        .active_profile()
        .map(|p| p.name)
        .unwrap_or_else(|_| "Balanced".to_string());
    tray.set_active_profile(active_name.into());
    tray.set_mode_badge(if app_state.is_mock { "DEMO" } else { "LIVE" }.into());

    let handles = UiHandles {
        tray: tray.as_weak(),
        qp: Rc::new(RefCell::new(None)),
        dash: Rc::new(RefCell::new(None)),
        weak_refs: Arc::new(Mutex::new(WeakUiRefs::default())),
        gate: gate.clone(),
        #[cfg(windows)]
        instance_guard: Rc::new(RefCell::new(Some(instance_guard))),
    };

    // On-demand telemetry thread: checks lightweight AC/Battery status every 3s when tray-only (~0% CPU).
    let worker_handle = {
        let state = app_state.clone();
        let gate_ref = gate.clone();
        let weak_refs = handles.weak_refs.clone();
        std::thread::spawn(move || {
            let mut last_power_source: Option<PowerSource> = None;
            loop {
                let (should_poll, shutting_down) = {
                    let (lock, cvar) = &*gate_ref;
                    let g = lock.lock().expect("visibility lock");
                    if !g.shutting_down && !g.should_poll() {
                        let (g, _) = cvar
                            .wait_timeout(g, Duration::from_secs(3))
                            .expect("visibility condvar");
                        (g.should_poll(), g.shutting_down)
                    } else {
                        (g.should_poll(), g.shutting_down)
                    }
                };
                if shutting_down {
                    break;
                }

                if !should_poll {
                    if !use_mock {
                        let current =
                            furina_core::providers::windows::power::read_ac_line_power_source();
                        if current != PowerSource::Unknown {
                            if let Some(prev) = last_power_source {
                                if prev != current {
                                    if let Ok(Some(active_id)) = state.db.get_active_profile_id() {
                                        let _ = state.profile_engine.activate_profile(&active_id);
                                    }
                                }
                            }
                            last_power_source = Some(current);
                        }
                    }
                    continue;
                }

                let interval_ms = state.polling_interval_ms().max(500);
                if let Ok(snap) = state.sample_and_record_telemetry() {
                    let current = snap.battery.power_source;
                    let mut auto_msg: Option<String> = None;
                    if current != PowerSource::Unknown {
                        if let Some(prev) = last_power_source {
                            if prev != current {
                                if let Ok(Some(active_id)) = state.db.get_active_profile_id() {
                                    if let Ok(report) =
                                        state.profile_engine.activate_profile(&active_id)
                                    {
                                        auto_msg = Some(format!(
                                            "Power source changed ({}) — {}",
                                            match current {
                                                PowerSource::Ac => "AC",
                                                PowerSource::Battery => "Battery",
                                                PowerSource::Unknown => "Unknown",
                                            },
                                            report.message
                                        ));
                                    }
                                }
                            }
                        }
                        last_power_source = Some(current);
                    }

                    let settings = state.db.get_settings().unwrap_or_default();
                    let refs = weak_refs.lock().map(|r| r.clone()).unwrap_or_default();
                    let _ = slint::invoke_from_event_loop(move || {
                        let qp_up = refs.qp.as_ref().and_then(|w| w.upgrade());
                        let d_up = refs.dash.as_ref().and_then(|w| w.upgrade());
                        push_telemetry_to_ui(&snap, &settings, qp_up.as_ref(), d_up.as_ref());
                        if let (Some(msg), Some(d)) = (auto_msg, d_up.as_ref()) {
                            d.set_status_banner(msg.into());
                        }
                    });
                }

                let (lock, cvar) = &*gate_ref;
                let g = lock.lock().expect("visibility lock");
                let _ = cvar.wait_timeout(g, Duration::from_millis(interval_ms));
            }
        })
    };

    // Tray callbacks
    {
        let state = app_state.clone();
        let h = handles.clone();
        tray.on_toggle_quick_panel(move || {
            let currently_vis = h
                .gate
                .0
                .lock()
                .map(|g| g.quick_panel_visible)
                .unwrap_or(false);
            if currently_vis {
                if let Some(q) = h.qp.borrow().as_ref() {
                    let _ = q.hide();
                }
                h.wake_poller(None, Some(false));
                trim_working_set();
            } else if ensure_quick_panel(&state, &h).is_ok() {
                if let Some(q) = h.qp.borrow().as_ref() {
                    #[cfg(windows)]
                    position_near_bottom_right(q);
                    let _ = q.show();
                }
                h.wake_poller(None, Some(true));
            }
        });
    }
    {
        let state = app_state.clone();
        let h = handles.clone();
        tray.on_open_dashboard(move || {
            if let Some(q) = h.qp.borrow().as_ref() {
                let _ = q.hide();
            }
            if ensure_dashboard(&state, &h).is_ok() {
                if let Some(d) = h.dash.borrow().as_ref() {
                    let _ = d.show();
                }
                h.wake_poller(Some(true), Some(false));
            }
        });
    }
    {
        let state = app_state.clone();
        let h = handles.clone();
        tray.on_select_profile_name(move |name| {
            if let Some(id) = find_profile_id_by_name(&state, name.as_str()) {
                activate_profile_by_id(&state, &h, &id);
            }
        });
    }
    {
        let state = app_state.clone();
        let h = handles.clone();
        tray.on_quit_app(move || trigger_shutdown(&state, &h));
    }

    if show_quick_panel_on_start {
        ensure_quick_panel(&app_state, &handles)?;
        if let Some(q) = handles.qp.borrow().as_ref() {
            #[cfg(windows)]
            position_near_bottom_right(q);
            q.show()?;
        }
    } else if show_dashboard_on_start {
        ensure_dashboard(&app_state, &handles)?;
        if let Some(d) = handles.dash.borrow().as_ref() {
            d.show()?;
        }
    } else {
        trim_working_set();
    }

    let res = slint::run_event_loop_until_quit();
    app_state.mark_shutting_down();
    if let Ok(mut g) = gate.0.lock() {
        g.shutting_down = true;
        gate.1.notify_all();
    }
    let _ = worker_handle.join();
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_cpu_preference_indices_roundtrip() {
        for idx in 0..=2 {
            assert_eq!(pref_to_idx(idx_to_pref(idx)), idx);
        }
    }

    #[test]
    fn resolves_profile_id_by_name_in_memory() {
        let db = Arc::new(Database::open_in_memory().expect("db"));
        let state = AppState::initialize_mock(db).expect("state");
        assert_eq!(
            find_profile_id_by_name(&state, "Balanced"),
            Some("builtin-balanced".to_string())
        );
        assert_eq!(
            find_profile_id_by_name(&state, "Power Saver"),
            Some("builtin-power-saver".to_string())
        );
        assert_eq!(find_profile_id_by_name(&state, "Nonexistent"), None);
    }
}
