#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use furina_core::core::state::AppState;
use furina_core::domain::device::PowerSource;
use furina_core::domain::profile::{CpuPowerPreference, ProfileInput};
use furina_core::domain::telemetry::TelemetrySnapshot;
use furina_core::storage::Database;
use slint::{
    CloseRequestResponse, ComponentHandle, Model, ModelRc, PhysicalPosition, VecModel, Weak,
};

slint::include_modules!();

#[derive(Default)]
struct VisibilityGate {
    panel_visible: bool,
    shutting_down: bool,
}

impl VisibilityGate {
    fn should_poll(&self) -> bool {
        !self.shutting_down && self.panel_visible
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

fn fmt_val(val: Option<f32>, unit: &str, decimals: usize) -> String {
    match val {
        Some(v) => format!("{v:.decimals$}{unit}"),
        None => "--".to_string(),
    }
}

fn fmt_clock(mhz: Option<f32>) -> String {
    match mhz {
        Some(v) if v >= 1000.0 => format!("{:.2} GHz", v / 1000.0),
        Some(v) => format!("{v:.0} MHz"),
        None => "--".to_string(),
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
        let title: Vec<u16> = "Mademoiselle Crabaletta\0".encode_utf16().collect();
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
        let sf = window.window().scale_factor().max(1.0);
        let w = if size.width > 0 {
            size.width as i32
        } else {
            (328.0 * sf) as i32
        };
        let h = if size.height > 0 {
            size.height as i32
        } else {
            (276.0 * sf) as i32
        };
        let x = (work.right - w - 12).max(work.left);
        let y = (work.bottom - h - 12).max(work.top);
        window.window().set_position(PhysicalPosition::new(x, y));
    }
}

#[derive(Default)]
struct BrightnessQueue {
    pending: HashMap<String, u8>,
    last_drag: Option<Instant>,
    shutting_down: bool,
}

#[derive(Clone, Default)]
struct WeakUiRefs {
    qp: Option<Weak<QuickPanelWindow>>,
}

#[derive(Clone)]
struct UiHandles {
    tray: Weak<FurinaTray>,
    qp: Rc<RefCell<Option<QuickPanelWindow>>>,
    weak_refs: Arc<Mutex<WeakUiRefs>>,
    gate: Arc<(Mutex<VisibilityGate>, Condvar)>,
    brightness_q: Arc<(Mutex<BrightnessQueue>, Condvar)>,
    toast_seq: Arc<AtomicU64>,
    #[cfg(windows)]
    instance_guard: Rc<RefCell<Option<windows::Win32::Foundation::HANDLE>>>,
}

impl UiHandles {
    fn set_panel_visible(&self, visible: bool) {
        let (lock, cvar) = &*self.gate;
        let mut g = lock.lock().expect("visibility lock");
        g.panel_visible = visible;
        cvar.notify_all();
    }

    fn show_toast(&self, msg: String) {
        if let Some(q) = self.qp.borrow().as_ref() {
            q.set_status_note(msg.into());
        }
        let seq = self.toast_seq.fetch_add(1, Ordering::Relaxed) + 1;
        let seq_ref = self.toast_seq.clone();
        let refs = self.weak_refs.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(2500));
            if seq_ref.load(Ordering::Relaxed) == seq {
                if let Ok(r) = refs.lock() {
                    if let Some(w) = r.qp.clone() {
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(q) = w.upgrade() {
                                q.set_status_note("".into());
                            }
                        });
                    }
                }
            }
        });
    }
}

fn push_telemetry_to_ui(
    snap: &TelemetrySnapshot,
    qp_opt: Option<&QuickPanelWindow>,
    dragging_now: bool,
) {
    let Some(qp) = qp_opt else { return };

    let power_str = match snap.power_source {
        PowerSource::Ac => "Ac",
        PowerSource::Battery => "Bat",
        PowerSource::Unknown => "--",
    };

    let cpu_line = format!(
        "{} · {} · {} · {}",
        fmt_val(snap.cpu_temp_c.value, "°C", 0),
        fmt_val(snap.cpu_power_watts.value, " W", 1),
        fmt_clock(snap.cpu_clock_mhz.value),
        fmt_val(snap.cpu_usage_percent.value, "%", 0),
    );
    let gpu_line = format!(
        "{} · {} · {} · {}",
        fmt_val(snap.gpu_temp_c.value, "°C", 0),
        fmt_val(snap.gpu_power_watts.value, " W", 1),
        fmt_val(snap.gpu_clock_mhz.value, " MHz", 0),
        fmt_val(snap.gpu_usage_percent.value, "%", 0),
    );
    let fan_line = format!(
        "Cpu {} · Gpu {} rpm",
        fmt_val(snap.fan_cpu_rpm.value, "", 0),
        fmt_val(snap.fan_gpu_rpm.value, "", 0),
    );
    let mem_line = format!(
        "{} / {:.1} GB",
        fmt_val(snap.memory_used_gb.value, "", 1),
        snap.memory_total_gb
    );
    let runtime = snap
        .battery
        .estimated_minutes_remaining
        .map(|m| format!(" · {}h {}m", m / 60, m % 60))
        .unwrap_or_default();
    let bat_line = format!("{}% · {}{runtime}", snap.battery.charge_percent, power_str);

    qp.set_power_source(power_str.into());
    qp.set_cpu_line(cpu_line.into());
    qp.set_gpu_line(gpu_line.into());
    qp.set_fan_line(fan_line.into());
    qp.set_mem_line(mem_line.into());
    qp.set_bat_line(bat_line.into());

    let current_model = qp.get_displays();
    let can_update_in_place = current_model.row_count() == snap.displays.len()
        && snap.displays.iter().enumerate().all(|(idx, disp)| {
            current_model
                .row_data(idx)
                .map(|r| r.id.as_str() == disp.id)
                .unwrap_or(false)
        });

    if can_update_in_place {
        if let Some(vec_model) = current_model
            .as_any()
            .downcast_ref::<VecModel<DisplayRow>>()
        {
            for (idx, disp) in snap.displays.iter().enumerate() {
                if let Some(mut row) = vec_model.row_data(idx) {
                    row.name = disp.name.clone().into();
                    row.details =
                        format!("{} · {} Hz", disp.resolution, disp.refresh_rate_hz).into();
                    row.status = disp.status_label.clone().into();
                    row.controllable = disp.brightness_controllable;
                    if !dragging_now {
                        row.brightness = disp.brightness_percent.unwrap_or(0) as i32;
                    }
                    vec_model.set_row_data(idx, row);
                }
            }
            return;
        }
    }

    let existing_brightness: HashMap<String, i32> = if dragging_now {
        (0..current_model.row_count())
            .filter_map(|i| current_model.row_data(i))
            .map(|r| (r.id.to_string(), r.brightness))
            .collect()
    } else {
        HashMap::new()
    };

    let disp_rows: Vec<DisplayRow> = snap
        .displays
        .iter()
        .map(|disp| {
            let brightness = existing_brightness
                .get(&disp.id)
                .copied()
                .unwrap_or_else(|| disp.brightness_percent.unwrap_or(0) as i32);
            DisplayRow {
                id: disp.id.clone().into(),
                name: disp.name.clone().into(),
                details: format!("{} · {} Hz", disp.resolution, disp.refresh_rate_hz).into(),
                status: disp.status_label.clone().into(),
                controllable: disp.brightness_controllable,
                brightness,
            }
        })
        .collect();
    qp.set_displays(ModelRc::new(VecModel::from(disp_rows)));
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
    let badge = if boot.device.is_mock { "Demo" } else { "Live" };

    if let Some(t) = handles.tray.upgrade() {
        t.set_active_profile(active_name.clone().into());
        t.set_mode_badge(badge.into());
    }

    let qp_borrow = handles.qp.borrow();
    if let Some(qp) = qp_borrow.as_ref() {
        qp.set_active_profile_id(boot.active_profile_id.clone().into());
        qp.set_active_profile(active_name.into());
        qp.set_mode_badge(badge.into());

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
        qp.set_profiles(ModelRc::new(VecModel::from(prof_rows)));

        let target_edit_id = selected_edit_id.unwrap_or(&boot.active_profile_id);
        if let Some(edit_prof) = boot
            .profiles
            .iter()
            .find(|p| p.id == target_edit_id)
            .or_else(|| boot.profiles.first())
        {
            qp.set_edit_profile_id(edit_prof.id.clone().into());
            qp.set_edit_name(edit_prof.name.clone().into());
            qp.set_edit_is_builtin(edit_prof.is_builtin);
            qp.set_edit_ac_brightness(
                edit_prof.ac_policy.display.internal_brightness_percent as i32,
            );
            qp.set_edit_bat_brightness(
                edit_prof.battery_policy.display.internal_brightness_percent as i32,
            );
            qp.set_edit_ac_cpu_pref(pref_to_idx(edit_prof.ac_policy.cpu.preference));
            qp.set_edit_bat_cpu_pref(pref_to_idx(edit_prof.battery_policy.cpu.preference));
            qp.set_edit_thermal_target(edit_prof.ac_policy.thermal.soft_temp_target_c as i32);
        }

        qp.set_set_autostart(boot.settings.start_with_windows);
        qp.set_set_min_tray(boot.settings.minimize_to_tray);
        qp.set_set_start_min(boot.settings.start_minimized);
        qp.set_set_polling_ms(boot.settings.polling_interval_ms as i32);
        #[cfg(windows)]
        qp.set_is_elevated(furina_core::providers::windows::autostart::is_process_elevated());
    }

    push_telemetry_to_ui(&boot.telemetry, qp_borrow.as_ref(), false);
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
    handles.show_toast(msg);
}

fn hide_panel_to_tray(handles: &UiHandles) {
    if let Some(q) = handles.qp.borrow().as_ref() {
        let _ = q.hide();
    }
    handles.set_panel_visible(false);
    trim_working_set();
}

fn show_panel_near_tray(app_state: &Arc<AppState>, handles: &UiHandles) {
    if ensure_quick_panel(app_state, handles).is_ok() {
        if let Some(q) = handles.qp.borrow().as_ref() {
            #[cfg(windows)]
            position_near_bottom_right(q);
            let _ = q.show();
            #[cfg(windows)]
            position_near_bottom_right(q);
        }
        handles.set_panel_visible(true);
    }
}

fn trigger_shutdown(app_state: &AppState, handles: &UiHandles) {
    app_state.mark_shutting_down();
    let (lock, cvar) = &*handles.gate;
    if let Ok(mut g) = lock.lock() {
        g.shutting_down = true;
        cvar.notify_all();
    }
    let (b_lock, b_cvar) = &*handles.brightness_q;
    if let Ok(mut b) = b_lock.lock() {
        b.shutting_down = true;
        b_cvar.notify_all();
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
        qp.on_select_profile_id(move |id| activate_profile_by_id(&state, &h, id.as_str()));
    }
    {
        let h = handles.clone();
        qp.on_set_display_brightness(move |id, val| {
            let clamped = if id.as_str() == "internal-panel-1" {
                val.clamp(5, 100) as u8
            } else {
                val.clamp(0, 100) as u8
            };
            if let Some(q) = h.qp.borrow().as_ref() {
                let rows = q.get_displays();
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
            let (lock, cvar) = &*h.brightness_q;
            if let Ok(mut b) = lock.lock() {
                b.pending.insert(id.to_string(), clamped);
                b.last_drag = Some(Instant::now());
                cvar.notify_one();
            }
        });
    }
    {
        let state = app_state.clone();
        let h = handles.clone();
        qp.on_select_edit_profile(move |id| {
            sync_full_bootstrap_to_ui(&state, &h, Some(id.as_str()));
        });
    }
    {
        let state = app_state.clone();
        let h = handles.clone();
        qp.on_new_custom_profile(move || {
            let (msg, new_id) = match state
                .profile_engine
                .duplicate_profile("builtin-balanced", None)
            {
                Ok(p) => (format!("Created {}", p.name), Some(p.id)),
                Err(e) => (e.to_string(), None),
            };
            sync_full_bootstrap_to_ui(&state, &h, new_id.as_deref());
            h.show_toast(msg);
        });
    }
    {
        let state = app_state.clone();
        let h = handles.clone();
        qp.on_duplicate_edit_profile(move || {
            let src =
                h.qp.borrow()
                    .as_ref()
                    .map(|q| q.get_edit_profile_id().to_string())
                    .unwrap_or_default();
            let (msg, new_id) = match state.profile_engine.duplicate_profile(&src, None) {
                Ok(p) => (format!("Duplicated {}", p.name), Some(p.id)),
                Err(e) => (e.to_string(), None),
            };
            sync_full_bootstrap_to_ui(&state, &h, new_id.as_deref());
            h.show_toast(msg);
        });
    }
    {
        let state = app_state.clone();
        let h = handles.clone();
        qp.on_delete_edit_profile(move || {
            let id =
                h.qp.borrow()
                    .as_ref()
                    .map(|q| q.get_edit_profile_id().to_string())
                    .unwrap_or_default();
            let msg = match state.profile_engine.delete_profile(&id) {
                Ok(()) => "Profile deleted".to_string(),
                Err(e) => e.to_string(),
            };
            sync_full_bootstrap_to_ui(&state, &h, None);
            h.show_toast(msg);
        });
    }
    {
        let state = app_state.clone();
        let h = handles.clone();
        qp.on_save_edit_profile(move || {
            let (id, name, ac_b, bat_b, ac_p, bat_p, therm) = {
                let b = h.qp.borrow();
                let Some(q) = b.as_ref() else { return };
                (
                    q.get_edit_profile_id().to_string(),
                    q.get_edit_name().to_string(),
                    q.get_edit_ac_brightness().clamp(5, 100) as u8,
                    q.get_edit_bat_brightness().clamp(5, 100) as u8,
                    idx_to_pref(q.get_edit_ac_cpu_pref()),
                    idx_to_pref(q.get_edit_bat_cpu_pref()),
                    q.get_edit_thermal_target().clamp(60, 95) as u8,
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
                    description: existing.description,
                    accent_color: existing.accent_color,
                    icon: existing.icon,
                    is_favorite: existing.is_favorite,
                    ac_policy: ac,
                    battery_policy: bat,
                    automation_rules: existing.automation_rules,
                },
            ) {
                Ok(p) => format!("Saved {}", p.name),
                Err(e) => e.to_string(),
            };
            sync_full_bootstrap_to_ui(&state, &h, Some(&id));
            h.show_toast(msg);
        });
    }
    {
        let state = app_state.clone();
        let h = handles.clone();
        qp.on_restore_defaults(move || {
            let msg = match state.profile_engine.restore_builtin_defaults() {
                Ok(r) => r.message,
                Err(e) => e.to_string(),
            };
            sync_full_bootstrap_to_ui(&state, &h, None);
            h.show_toast(msg);
        });
    }
    {
        let state = app_state.clone();
        let h = handles.clone();
        qp.on_save_settings(move || {
            let (auto, min_t, start_m, poll_ms) = {
                let b = h.qp.borrow();
                let Some(q) = b.as_ref() else { return };
                (
                    q.get_set_autostart(),
                    q.get_set_min_tray(),
                    q.get_set_start_min(),
                    q.get_set_polling_ms().clamp(500, 10_000) as u64,
                )
            };
            let mut current = state.db.get_settings().unwrap_or_default();
            current.start_with_windows = auto;
            current.minimize_to_tray = min_t;
            current.start_minimized = start_m;
            current.polling_interval_ms = poll_ms;
            let msg = match state.update_settings(current) {
                Ok(_) => "Settings saved".to_string(),
                Err(e) => e.to_string(),
            };
            sync_full_bootstrap_to_ui(&state, &h, None);
            h.show_toast(msg);
        });
    }
    {
        let h = handles.clone();
        qp.on_relaunch_as_admin(move || {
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
                        let (lock, cvar) = &*h.gate;
                        if let Ok(mut g) = lock.lock() {
                            g.shutting_down = true;
                            cvar.notify_all();
                        }
                        let _ = slint::quit_event_loop();
                    }
                    Err(err) => {
                        *h.instance_guard.borrow_mut() = acquire_single_instance_or_focus();
                        if let Some(q) = h.qp.borrow().as_ref() {
                            q.set_status_note(err.to_string().into());
                        }
                    }
                }
            }
        });
    }
    {
        let h = handles.clone();
        qp.on_dismiss_status(move || {
            h.toast_seq.fetch_add(1, Ordering::Relaxed);
            if let Some(q) = h.qp.borrow().as_ref() {
                q.set_status_note("".into());
            }
        });
    }
    {
        let h = handles.clone();
        qp.on_hide_panel(move || hide_panel_to_tray(&h));
    }
    {
        let state = app_state.clone();
        let h = handles.clone();
        qp.on_quit_app(move || trigger_shutdown(&state, &h));
    }
    {
        let state = app_state.clone();
        let h = handles.clone();
        qp.window().on_close_requested(move || {
            let min_to_tray = state
                .db
                .get_settings()
                .map(|s| s.minimize_to_tray)
                .unwrap_or(true);
            if min_to_tray {
                hide_panel_to_tray(&h);
            } else {
                trigger_shutdown(&state, &h);
            }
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

fn main() -> Result<(), slint::PlatformError> {
    #[cfg(windows)]
    let instance_guard = match acquire_single_instance_or_focus() {
        Some(h) => h,
        None => return Ok(()),
    };

    let args: Vec<String> = std::env::args().collect();
    let use_mock = args.iter().any(|a| a == "--mock");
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
        .expect("Failed to initialize core"),
    );

    let start_minimized_pref = app_state
        .db
        .get_settings()
        .map(|s| s.start_minimized)
        .unwrap_or(false);
    let show_panel_on_start = !force_minimized && !start_minimized_pref;

    let gate = Arc::new((
        Mutex::new(VisibilityGate {
            panel_visible: show_panel_on_start,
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
    tray.set_mode_badge(if app_state.is_mock { "Demo" } else { "Live" }.into());

    let brightness_q = Arc::new((Mutex::new(BrightnessQueue::default()), Condvar::new()));

    let handles = UiHandles {
        tray: tray.as_weak(),
        qp: Rc::new(RefCell::new(None)),
        weak_refs: Arc::new(Mutex::new(WeakUiRefs::default())),
        gate: gate.clone(),
        brightness_q: brightness_q.clone(),
        toast_seq: Arc::new(AtomicU64::new(0)),
        #[cfg(windows)]
        instance_guard: Rc::new(RefCell::new(Some(instance_guard))),
    };

    // Dedicated coalescing brightness worker so dragging DDC/CI & WMI bars runs at 60fps
    let brightness_worker = {
        let state = app_state.clone();
        let bq = brightness_q.clone();
        let weak_refs = handles.weak_refs.clone();
        std::thread::spawn(move || loop {
            let batch: Vec<(String, u8)> = {
                let (lock, cvar) = &*bq;
                let mut g = lock.lock().expect("brightness lock");
                while g.pending.is_empty() && !g.shutting_down {
                    g = cvar.wait(g).expect("brightness condvar");
                }
                if g.shutting_down {
                    break;
                }
                std::mem::take(&mut g.pending).into_iter().collect()
            };
            // Coalesce rapid drag events slightly before dispatching slow I2C/DDC calls
            std::thread::sleep(Duration::from_millis(30));
            let final_batch: Vec<(String, u8)> = {
                let (lock, _) = &*bq;
                let mut g = lock.lock().expect("brightness lock");
                let mut merged: HashMap<String, u8> = batch.into_iter().collect();
                for (k, v) in std::mem::take(&mut g.pending) {
                    merged.insert(k, v);
                }
                merged.into_iter().collect()
            };
            for (id, val) in final_batch {
                if let Err(err) = state.profile_engine.set_display_brightness(&id, val) {
                    let msg = err.to_string();
                    let refs = weak_refs.lock().map(|r| r.clone()).unwrap_or_default();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(q) = refs.qp.as_ref().and_then(|w| w.upgrade()) {
                            q.set_status_note(msg.into());
                        }
                    });
                }
            }
        })
    };

    // On-demand telemetry thread: checks lightweight AC/Battery status every 3s when tray-only (~0% CPU).
    let worker_handle = {
        let state = app_state.clone();
        let gate_ref = gate.clone();
        let bq_ref = brightness_q.clone();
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
                                        auto_msg = Some(report.message);
                                    }
                                }
                            }
                        }
                        last_power_source = Some(current);
                    }

                    let dragging_now = bq_ref
                        .0
                        .lock()
                        .ok()
                        .and_then(|b| b.last_drag)
                        .map(|t| t.elapsed() < Duration::from_millis(800))
                        .unwrap_or(false);

                    let refs = weak_refs.lock().map(|r| r.clone()).unwrap_or_default();
                    let _ = slint::invoke_from_event_loop(move || {
                        let qp_up = refs.qp.as_ref().and_then(|w| w.upgrade());
                        push_telemetry_to_ui(&snap, qp_up.as_ref(), dragging_now);
                        if let (Some(msg), Some(q)) = (auto_msg, qp_up.as_ref()) {
                            q.set_status_note(msg.into());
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
            let currently_vis = h.gate.0.lock().map(|g| g.panel_visible).unwrap_or(false);
            if currently_vis {
                hide_panel_to_tray(&h);
            } else {
                show_panel_near_tray(&state, &h);
            }
        });
    }
    {
        let state = app_state.clone();
        let h = handles.clone();
        tray.on_open_panel(move || show_panel_near_tray(&state, &h));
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

    if show_panel_on_start {
        show_panel_near_tray(&app_state, &handles);
    } else {
        trim_working_set();
    }

    let res = slint::run_event_loop_until_quit();
    app_state.mark_shutting_down();
    if let Ok(mut g) = gate.0.lock() {
        g.shutting_down = true;
        gate.1.notify_all();
    }
    if let Ok(mut b) = brightness_q.0.lock() {
        b.shutting_down = true;
        brightness_q.1.notify_all();
    }
    let _ = worker_handle.join();
    let _ = brightness_worker.join();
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
