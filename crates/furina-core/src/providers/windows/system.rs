#![deny(unsafe_op_in_unsafe_fn)]

use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};

use windows::core::BOOL;
use windows::Win32::Devices::Display::{
    DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
    GetPhysicalMonitorsFromHMONITOR, SetMonitorBrightness, PHYSICAL_MONITOR,
};
use windows::Win32::Foundation::{FILETIME, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayDevicesW, EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW, DEVMODEW,
    DISPLAY_DEVICEW, ENUM_CURRENT_SETTINGS, HDC, HMONITOR, MONITORINFOEXW,
};
use windows::Win32::System::SystemInformation::{
    GetLogicalProcessorInformationEx, GetSystemInfo, GlobalMemoryStatusEx, RelationProcessorCore,
    MEMORYSTATUSEX, SYSTEM_INFO, SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
};
use windows::Win32::System::Threading::GetSystemTimes;
use winreg::enums::HKEY_LOCAL_MACHINE;
use winreg::RegKey;

use crate::domain::device::{DeviceIdentity, DisplayInfo};
use crate::error::{FurinaError, FurinaResult};

use super::wmi::{read_internal_brightness, WmiBrightnessInfo};

const DISPLAY_DEVICE_ATTACHED_TO_DESKTOP: u32 = 0x0000_0001;
const DISPLAY_DEVICE_PRIMARY_DEVICE: u32 = 0x0000_0004;
const EDD_GET_DEVICE_INTERFACE_NAME: u32 = 0x0000_0001;

#[derive(Debug, Clone)]
struct DdcCacheState {
    topology_key: Vec<(String, String)>,
    probes: Vec<MonitorBrightnessProbe>,
}

static DDC_CACHE: OnceLock<Mutex<DdcCacheState>> = OnceLock::new();
static EDID_NAME_CACHE: OnceLock<Mutex<std::collections::HashMap<String, String>>> =
    OnceLock::new();

fn ddc_cache() -> &'static Mutex<DdcCacheState> {
    DDC_CACHE.get_or_init(|| {
        Mutex::new(DdcCacheState {
            topology_key: Vec::new(),
            probes: Vec::new(),
        })
    })
}

fn parse_edid_monitor_name(edid: &[u8]) -> Option<String> {
    if edid.len() < 128 {
        return None;
    }
    for offset in [54usize, 72, 90, 108] {
        let block = edid.get(offset..offset + 18)?;
        if block[0] == 0x00 && block[1] == 0x00 && block[2] == 0x00 && block[3] == 0xFC {
            let raw = String::from_utf8_lossy(&block[5..18]);
            let cleaned = raw
                .trim_matches(|c: char| c == '\n' || c == '\r' || c == '\0' || c.is_whitespace())
                .to_string();
            if !cleaned.is_empty() {
                return Some(cleaned);
            }
        }
    }
    None
}

fn read_edid_monitor_name(mon_id: &str) -> Option<String> {
    if mon_id.is_empty() {
        return None;
    }
    let cache = EDID_NAME_CACHE.get_or_init(|| Mutex::new(std::collections::HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(cached) = guard.get(mon_id) {
            return (!cached.is_empty()).then(|| cached.clone());
        }
    }

    // `mon_id` from EDD_GET_DEVICE_INTERFACE_NAME looks like `\\?\DISPLAY#MSI5BC2#5&2bf540fa&0&UID4352#{...}`
    let parts: Vec<&str> = mon_id
        .split(['#', '\\'])
        .filter(|s| !s.is_empty())
        .collect();
    let mut found: Option<String> = None;
    if let Some(pos) = parts
        .iter()
        .position(|p| p.eq_ignore_ascii_case("DISPLAY") || p.eq_ignore_ascii_case("MONITOR"))
    {
        if let (Some(model), Some(inst)) = (parts.get(pos + 1), parts.get(pos + 2)) {
            let reg_path =
                format!(r"SYSTEM\CurrentControlSet\Enum\DISPLAY\{model}\{inst}\Device Parameters");
            if let Ok(key) =
                winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE).open_subkey(&reg_path)
            {
                if let Ok(raw) = key.get_raw_value("EDID") {
                    found = parse_edid_monitor_name(&raw.bytes);
                }
            }
        }
    }

    if let Ok(mut guard) = cache.lock() {
        guard.insert(mon_id.to_string(), found.clone().unwrap_or_default());
    }
    found
}

#[derive(Debug, Clone, Copy)]
struct CpuTimesSample {
    idle: u64,
    kernel: u64,
    user: u64,
}

/// Computes live system-wide CPU utilization % via `GetSystemTimes` deltas.
pub struct CpuUsageTracker {
    prev: Mutex<Option<CpuTimesSample>>,
}

impl Default for CpuUsageTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl CpuUsageTracker {
    pub fn new() -> Self {
        Self {
            prev: Mutex::new(read_cpu_times()),
        }
    }

    pub fn sample_percent(&self) -> Option<f32> {
        let current = read_cpu_times()?;
        let mut guard = self.prev.lock().ok()?;
        let previous = *guard;
        *guard = Some(current);

        let prev = previous?;
        let idle_diff = current.idle.saturating_sub(prev.idle);
        let kernel_diff = current.kernel.saturating_sub(prev.kernel);
        let user_diff = current.user.saturating_sub(prev.user);
        let total = kernel_diff + user_diff;
        if total == 0 {
            return None;
        }
        let busy = total.saturating_sub(idle_diff);
        let pct = (busy as f64 / total as f64) * 100.0;
        Some(((pct as f32).clamp(0.0, 100.0) * 10.0).round() / 10.0)
    }
}

fn filetime_to_u64(ft: FILETIME) -> u64 {
    (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime)
}

fn read_cpu_times() -> Option<CpuTimesSample> {
    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: All three pointers point to stack-allocated `FILETIME` structs.
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
    Some(CpuTimesSample {
        idle: filetime_to_u64(idle),
        kernel: filetime_to_u64(kernel),
        user: filetime_to_u64(user),
    })
}

fn read_reg_str(root: winreg::HKEY, subkey: &str, value_name: &str) -> Option<String> {
    let key = RegKey::predef(root).open_subkey(subkey).ok()?;
    let val: String = key.get_value(value_name).ok()?;
    let trimmed = val.trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

/// Reads live memory usage `(used_gb, total_gb)` via `GlobalMemoryStatusEx`.
pub fn read_memory_usage_gb() -> (Option<f32>, f32) {
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `dwLength` is initialized to `size_of::<MEMORYSTATUSEX>()` as required by Win32.
    if unsafe { GlobalMemoryStatusEx(&mut status) }.is_ok() {
        let total_gb =
            ((status.ullTotalPhys as f64 / (1024.0 * 1024.0 * 1024.0)) * 10.0).round() / 10.0;
        let used_bytes = status.ullTotalPhys.saturating_sub(status.ullAvailPhys);
        let used_gb = ((used_bytes as f64 / (1024.0 * 1024.0 * 1024.0)) * 10.0).round() / 10.0;
        (Some(used_gb as f32), total_gb as f32)
    } else {
        (None, 0.0)
    }
}

fn utf16_cstr_to_string(slice: &[u16]) -> String {
    let len = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    String::from_utf16_lossy(&slice[..len]).trim().to_string()
}

fn enumerate_gpu_names() -> (String, String) {
    let mut names = Vec::new();
    let mut idx = 0u32;
    loop {
        let mut dev = DISPLAY_DEVICEW {
            cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        // SAFETY: `dev.cb` is set to `size_of::<DISPLAY_DEVICEW>()` and `lpdevice` is None.
        let ok = unsafe { EnumDisplayDevicesW(None, idx, &mut dev, 0) };
        if !ok.as_bool() {
            break;
        }
        let name = utf16_cstr_to_string(&dev.DeviceString);
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
        idx += 1;
    }

    let primary = names
        .iter()
        .find(|n| n.to_uppercase().contains("NVIDIA") || n.to_uppercase().contains("RTX"))
        .cloned()
        .or_else(|| names.first().cloned())
        .unwrap_or_else(|| "Unknown GPU".to_string());

    let integrated = names
        .iter()
        .find(|n| *n != &primary)
        .cloned()
        .unwrap_or_else(|| "Not Detected".to_string());

    (primary, integrated)
}

/// Reads real system identity from Windows Registry and Win32 system APIs.
pub fn read_real_device_identity() -> DeviceIdentity {
    let manufacturer = read_reg_str(
        HKEY_LOCAL_MACHINE,
        r"HARDWARE\DESCRIPTION\System\BIOS",
        "SystemManufacturer",
    )
    .unwrap_or_else(|| "Unknown".to_string());

    let model = read_reg_str(
        HKEY_LOCAL_MACHINE,
        r"HARDWARE\DESCRIPTION\System\BIOS",
        "SystemProductName",
    )
    .unwrap_or_else(|| "Unknown Model".to_string());

    let sku = read_reg_str(
        HKEY_LOCAL_MACHINE,
        r"HARDWARE\DESCRIPTION\System\BIOS",
        "SystemSKU",
    )
    .unwrap_or_else(|| model.clone());

    let bios_version = read_reg_str(
        HKEY_LOCAL_MACHINE,
        r"HARDWARE\DESCRIPTION\System\BIOS",
        "BIOSVersion",
    )
    .unwrap_or_else(|| "Unknown".to_string());

    let cpu_name = read_reg_str(
        HKEY_LOCAL_MACHINE,
        r"HARDWARE\DESCRIPTION\System\CentralProcessor\0",
        "ProcessorNameString",
    )
    .unwrap_or_else(|| "Unknown Processor".to_string());

    let mut sys_info = SYSTEM_INFO::default();
    // SAFETY: `sys_info` is a valid stack-allocated `SYSTEM_INFO`.
    unsafe { GetSystemInfo(&mut sys_info) };
    let logical_threads = sys_info.dwNumberOfProcessors;
    let physical_cores = read_physical_core_count().unwrap_or(logical_threads);

    let os_product = read_reg_str(
        HKEY_LOCAL_MACHINE,
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        "ProductName",
    )
    .unwrap_or_else(|| "Windows 11".to_string());
    let display_ver = read_reg_str(
        HKEY_LOCAL_MACHINE,
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        "DisplayVersion",
    )
    .unwrap_or_default();
    let build = read_reg_str(
        HKEY_LOCAL_MACHINE,
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        "CurrentBuildNumber",
    )
    .unwrap_or_default();
    let os_version = format!("{os_product} {display_ver} (Build {build})")
        .trim()
        .to_string();

    let (_, total_gb) = read_memory_usage_gb();
    let (gpu_primary, gpu_integrated) = enumerate_gpu_names();

    DeviceIdentity {
        manufacturer,
        model,
        sku,
        bios_version,
        cpu_name,
        cpu_cores: physical_cores,
        cpu_threads: logical_threads,
        gpu_primary,
        gpu_integrated,
        memory_total_gb: total_gb,
        os_version,
        adapter_rated_watts: None,
        is_mock: false,
    }
}

#[derive(Debug, Clone)]
struct MonitorBrightnessProbe {
    device_name: String,
    ddc_brightness: Option<u8>,
}

unsafe extern "system" fn enum_monitor_cb(
    hmonitor: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    // SAFETY: `lparam` points to a `Vec<MonitorBrightnessProbe>` alive for `EnumDisplayMonitors`.
    let probes = unsafe { &mut *(lparam.0 as *mut Vec<MonitorBrightnessProbe>) };

    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: `info` header `cbSize` is initialized and points to valid stack memory.
    let got_info = unsafe { GetMonitorInfoW(hmonitor, &mut info.monitorInfo) }.as_bool();
    if !got_info {
        return BOOL(1);
    }
    let device_name = utf16_cstr_to_string(&info.szDevice);

    let mut ddc_brightness = None;
    let mut count = 0u32;
    // SAFETY: Queries physical monitor count for `hmonitor`.
    if unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(hmonitor, &mut count) }.is_ok() && count > 0
    {
        let mut phys = vec![PHYSICAL_MONITOR::default(); count as usize];
        // SAFETY: `phys` buffer length equals `count` from `GetNumberOfPhysicalMonitorsFromHMONITOR`.
        if unsafe { GetPhysicalMonitorsFromHMONITOR(hmonitor, &mut phys) }.is_ok() {
            let mut min_b = 0u32;
            let mut cur_b = 0u32;
            let mut max_b = 0u32;
            // SAFETY: `phys[0].hPhysicalMonitor` is valid until `DestroyPhysicalMonitors`.
            if unsafe {
                GetMonitorBrightness(phys[0].hPhysicalMonitor, &mut min_b, &mut cur_b, &mut max_b)
            } != 0
                && max_b > min_b
            {
                let pct = ((cur_b - min_b) as f32 / (max_b - min_b) as f32) * 100.0;
                ddc_brightness = Some(pct.round().clamp(0.0, 100.0) as u8);
            }
            // SAFETY: Releases physical monitor handles obtained above.
            let _ = unsafe { DestroyPhysicalMonitors(&phys) };
        }
    }

    probes.push(MonitorBrightnessProbe {
        device_name,
        ddc_brightness,
    });
    BOOL(1)
}

fn read_physical_core_count() -> Option<u32> {
    let mut len = 0u32;
    // SAFETY: Queries required buffer size with null pointer (`len == 0`).
    let _ = unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, None, &mut len) };
    if len == 0 {
        return None;
    }
    let mut buf = vec![0u8; len as usize];
    // SAFETY: `buf` has capacity `len` bytes aligned for `SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX`.
    let ok = unsafe {
        GetLogicalProcessorInformationEx(
            RelationProcessorCore,
            Some(
                buf.as_mut_ptr()
                    .cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>(),
            ),
            &mut len,
        )
    };
    if ok.is_err() {
        return None;
    }
    let mut count = 0u32;
    let mut offset = 0usize;
    while offset + std::mem::size_of::<u32>() * 2 <= len as usize {
        // SAFETY: `offset` is bounded by `len` returned from `GetLogicalProcessorInformationEx`.
        let info = unsafe {
            &*(buf.as_ptr().add(offset) as *const SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX)
        };
        if info.Size == 0 {
            break;
        }
        count += 1;
        offset += info.Size as usize;
    }
    (count > 0).then_some(count)
}

/// Enumerates attached displays and attaches real WMI or DDC/CI brightness capabilities.
pub fn enumerate_real_displays() -> Vec<DisplayInfo> {
    let wmi_internal = read_internal_brightness();

    let mut ddc_probes: Vec<MonitorBrightnessProbe> = Vec::new();
    let lparam = LPARAM((&mut ddc_probes as *mut Vec<MonitorBrightnessProbe>) as isize);
    // SAFETY: `enum_monitor_cb` receives pointer to `ddc_probes` which lives across the call.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(enum_monitor_cb), lparam) };
    enumerate_displays_with_probes(wmi_internal.as_ref(), &ddc_probes)
}

/// Fast display enumeration for telemetry ticks with topology-cached DDC/CI probing.
pub fn enumerate_displays_fast(wmi_internal: Option<&WmiBrightnessInfo>) -> Vec<DisplayInfo> {
    let topology_key = collect_display_topology();
    let cached_probes = {
        if let Ok(guard) = ddc_cache().lock() {
            if guard.topology_key == topology_key {
                Some(guard.probes.clone())
            } else {
                None
            }
        } else {
            None
        }
    };

    let probes = match cached_probes {
        Some(p) => p,
        None => {
            let mut fresh_probes: Vec<MonitorBrightnessProbe> = Vec::new();
            let lparam = LPARAM((&mut fresh_probes as *mut Vec<MonitorBrightnessProbe>) as isize);
            // SAFETY: `enum_monitor_cb` receives pointer to `fresh_probes` which lives across the call.
            let _ = unsafe { EnumDisplayMonitors(None, None, Some(enum_monitor_cb), lparam) };
            if let Ok(mut guard) = ddc_cache().lock() {
                guard.topology_key = topology_key;
                guard.probes = fresh_probes.clone();
            }
            fresh_probes
        }
    };

    enumerate_displays_with_probes(wmi_internal, &probes)
}

fn collect_display_topology() -> Vec<(String, String)> {
    let mut keys = Vec::new();
    let mut idx = 0u32;
    loop {
        let mut dev = DISPLAY_DEVICEW {
            cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        // SAFETY: `dev.cb` is initialized.
        if !unsafe { EnumDisplayDevicesW(None, idx, &mut dev, 0) }.as_bool() {
            break;
        }
        idx += 1;
        if (dev.StateFlags.0 & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP) == 0 {
            continue;
        }
        let dev_name = utf16_cstr_to_string(&dev.DeviceName);
        let mut mon_dev = DISPLAY_DEVICEW {
            cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        // SAFETY: Queries child monitor device ID for `dev.DeviceName`.
        let mon_id = if unsafe {
            EnumDisplayDevicesW(
                windows::core::PCWSTR(dev.DeviceName.as_ptr()),
                0,
                &mut mon_dev,
                EDD_GET_DEVICE_INTERFACE_NAME,
            )
        }
        .as_bool()
        {
            utf16_cstr_to_string(&mon_dev.DeviceID)
        } else {
            String::new()
        };
        keys.push((dev_name, mon_id));
    }
    keys
}

fn matches_wmi_instance(mon_id: &str, wmi_instance_name: &str) -> bool {
    if mon_id.is_empty() || wmi_instance_name.is_empty() {
        return false;
    }
    // `wmi_instance_name` looks like `DISPLAY\<PNP_ID>\<INSTANCE>_0`.
    // `mon_id` with EDD_GET_DEVICE_INTERFACE_NAME looks like `\\?\DISPLAY#<PNP_ID>#<INSTANCE>#{guid}`.
    // Without interface name it looks like `MONITOR\<PNP_ID>\{guid}\0001`.
    let wmi_parts: Vec<&str> = wmi_instance_name.split('\\').collect();
    let wmi_pnp = wmi_parts.get(1).copied().unwrap_or("");
    let wmi_inst = wmi_parts
        .get(2)
        .map(|s| s.rsplit_once('_').map(|(head, _)| head).unwrap_or(s))
        .unwrap_or("");

    let upper_mon = mon_id.to_ascii_uppercase();
    let upper_pnp = wmi_pnp.to_ascii_uppercase();
    if upper_pnp.is_empty() {
        return false;
    }
    if !wmi_inst.is_empty() {
        let upper_inst = wmi_inst.to_ascii_uppercase();
        if upper_mon.contains(&format!("#{upper_pnp}#{upper_inst}#")) {
            return true;
        }
    }
    upper_mon.contains(&format!("\\{upper_pnp}\\")) || upper_mon.contains(&format!("#{upper_pnp}#"))
}

fn enumerate_displays_with_probes(
    wmi_internal: Option<&WmiBrightnessInfo>,
    ddc_probes: &[MonitorBrightnessProbe],
) -> Vec<DisplayInfo> {
    struct RawDisplay {
        dev_name: String,
        gpu_label: String,
        is_primary: bool,
        resolution: String,
        refresh_rate_hz: u32,
        monitor_name: String,
        wmi_matched: bool,
    }

    let mut raw_list = Vec::new();
    let mut idx = 0u32;
    loop {
        let mut dev = DISPLAY_DEVICEW {
            cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        // SAFETY: `dev.cb` is initialized.
        if !unsafe { EnumDisplayDevicesW(None, idx, &mut dev, 0) }.as_bool() {
            break;
        }
        idx += 1;

        if (dev.StateFlags.0 & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP) == 0 {
            continue;
        }

        let dev_name = utf16_cstr_to_string(&dev.DeviceName);
        let gpu_label = utf16_cstr_to_string(&dev.DeviceString);
        let is_primary = (dev.StateFlags.0 & DISPLAY_DEVICE_PRIMARY_DEVICE) != 0;

        let mut dm = DEVMODEW {
            dmSize: std::mem::size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        // SAFETY: `dev.DeviceName` is a NUL-terminated UTF-16 display device name and `dm.dmSize` is set.
        let has_mode = unsafe {
            EnumDisplaySettingsW(
                windows::core::PCWSTR(dev.DeviceName.as_ptr()),
                ENUM_CURRENT_SETTINGS,
                &mut dm,
            )
        }
        .as_bool();

        let resolution = if has_mode {
            format!("{} x {}", dm.dmPelsWidth, dm.dmPelsHeight)
        } else {
            "Unknown".to_string()
        };
        let refresh_rate_hz = if has_mode { dm.dmDisplayFrequency } else { 60 };

        let mut mon_dev = DISPLAY_DEVICEW {
            cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        // SAFETY: Reads child monitor friendly name and device ID for `dev.DeviceName`.
        let (monitor_name, mon_id) = if unsafe {
            EnumDisplayDevicesW(
                windows::core::PCWSTR(dev.DeviceName.as_ptr()),
                0,
                &mut mon_dev,
                0,
            )
        }
        .as_bool()
        {
            let m = utf16_cstr_to_string(&mon_dev.DeviceString);
            let mut iface_dev = DISPLAY_DEVICEW {
                cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
                ..Default::default()
            };
            let id = if unsafe {
                EnumDisplayDevicesW(
                    windows::core::PCWSTR(dev.DeviceName.as_ptr()),
                    0,
                    &mut iface_dev,
                    EDD_GET_DEVICE_INTERFACE_NAME,
                )
            }
            .as_bool()
            {
                utf16_cstr_to_string(&iface_dev.DeviceID)
            } else {
                utf16_cstr_to_string(&mon_dev.DeviceID)
            };
            let friendly = read_edid_monitor_name(&id).unwrap_or(m);
            (
                if friendly.is_empty() {
                    dev_name.clone()
                } else {
                    friendly
                },
                id,
            )
        } else {
            (dev_name.clone(), String::new())
        };

        let wmi_matched = wmi_internal
            .map(|w| matches_wmi_instance(&mon_id, &w.instance_name))
            .unwrap_or(false);

        raw_list.push(RawDisplay {
            dev_name,
            gpu_label,
            is_primary,
            resolution,
            refresh_rate_hz,
            monitor_name,
            wmi_matched,
        });
    }

    let any_wmi_matched = raw_list.iter().any(|r| r.wmi_matched);
    let mut displays = Vec::with_capacity(raw_list.len());

    for raw in raw_list {
        let is_internal = if any_wmi_matched {
            raw.wmi_matched
        } else {
            raw.is_primary && wmi_internal.is_some()
        };
        let ddc_match = ddc_probes
            .iter()
            .find(|p| p.device_name == raw.dev_name)
            .and_then(|p| p.ddc_brightness);

        let (id, brightness_controllable, brightness_percent, ddc_ci_supported, status_label) =
            if is_internal {
                (
                    "internal-panel-1".to_string(),
                    true,
                    wmi_internal.as_ref().map(|w| w.current_brightness),
                    false,
                    "LIVE (WMI)".to_string(),
                )
            } else if let Some(ddc_pct) = ddc_match {
                (
                    format!("external-{}", raw.dev_name),
                    true,
                    Some(ddc_pct),
                    true,
                    "LIVE (DDC/CI)".to_string(),
                )
            } else {
                (
                    format!("external-{}", raw.dev_name),
                    false,
                    None,
                    false,
                    "DDC/CI Off / HDR Locked".to_string(),
                )
            };

        displays.push(DisplayInfo {
            id,
            name: raw.monitor_name,
            is_internal,
            resolution: raw.resolution,
            refresh_rate_hz: raw.refresh_rate_hz,
            hdr_supported: false,
            ddc_ci_supported,
            brightness_controllable,
            brightness_percent,
            manufacturer_code: raw.gpu_label,
            connection_type: if is_internal {
                "Internal Display (WMI)".to_string()
            } else {
                raw.dev_name
            },
            status_label,
        });
    }

    displays
}

/// Applies brightness to an external DDC/CI monitor matching `display_id` (`external-\\.\DISPLAYx`).
pub fn set_external_ddc_brightness(display_id: &str, percent: u8) -> FurinaResult<u8> {
    let target_dev = display_id
        .strip_prefix("external-")
        .ok_or_else(|| FurinaError::NotFound(format!("Display '{display_id}'")))?;

    struct WriteTarget<'a> {
        dev_name: &'a str,
        percent: u8,
        result: Option<FurinaResult<u8>>,
    }

    unsafe extern "system" fn write_cb(
        hmonitor: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        // SAFETY: `lparam` points to stack-allocated `WriteTarget`.
        let target = unsafe { &mut *(lparam.0 as *mut WriteTarget<'_>) };
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        // SAFETY: `info.monitorInfo.cbSize` is initialized.
        if !unsafe { GetMonitorInfoW(hmonitor, &mut info.monitorInfo) }.as_bool() {
            return BOOL(1);
        }
        if utf16_cstr_to_string(&info.szDevice) != target.dev_name {
            return BOOL(1);
        }

        let mut count = 0u32;
        // SAFETY: Queries physical monitor count.
        if unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(hmonitor, &mut count) }.is_err()
            || count == 0
        {
            target.result = Some(Err(FurinaError::CapabilityBlocked {
                capability: "display.external_brightness.write".to_string(),
                reason: "No physical DDC/CI monitor handles exposed.".to_string(),
            }));
            return BOOL(0);
        }

        let mut phys = vec![PHYSICAL_MONITOR::default(); count as usize];
        // SAFETY: `phys` is sized to `count`.
        if unsafe { GetPhysicalMonitorsFromHMONITOR(hmonitor, &mut phys) }.is_err() {
            target.result = Some(Err(FurinaError::Provider {
                provider: "WindowsDDC".to_string(),
                message: "GetPhysicalMonitorsFromHMONITOR failed".to_string(),
            }));
            return BOOL(0);
        }

        let mut min_b = 0u32;
        let mut cur_b = 0u32;
        let mut max_b = 100u32;
        // SAFETY: Reads DDC/CI min/max brightness range.
        let got = unsafe {
            GetMonitorBrightness(phys[0].hPhysicalMonitor, &mut min_b, &mut cur_b, &mut max_b)
        };
        if got == 0 || max_b <= min_b {
            // SAFETY: Releases physical monitors before returning error.
            let _ = unsafe { DestroyPhysicalMonitors(&phys) };
            target.result = Some(Err(FurinaError::CapabilityBlocked {
                capability: "display.external_brightness.write".to_string(),
                reason: "Monitor tidak merespons DDC/CI. Pastikan DDC/CI = On di menu OSD monitor atau matikan HDR jika terkunci.".to_string(),
            }));
            return BOOL(0);
        }

        let raw_target =
            min_b + (((f32::from(target.percent) / 100.0) * (max_b - min_b) as f32).round() as u32);
        // SAFETY: Writes validated DDC/CI brightness value within `[min_b, max_b]`.
        let set_ok = unsafe { SetMonitorBrightness(phys[0].hPhysicalMonitor, raw_target) };
        // SAFETY: Releases physical monitor handles.
        let _ = unsafe { DestroyPhysicalMonitors(&phys) };

        target.result = Some(if set_ok != 0 {
            Ok(target.percent)
        } else {
            Err(FurinaError::Provider {
                provider: "WindowsDDC".to_string(),
                message: "SetMonitorBrightness failed on external display".to_string(),
            })
        });
        BOOL(0)
    }

    let mut target = WriteTarget {
        dev_name: target_dev,
        percent,
        result: None,
    };
    let lparam = LPARAM((&mut target as *mut WriteTarget<'_>) as isize);
    // SAFETY: `target` stays pinned on stack throughout `EnumDisplayMonitors`.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(write_cb), lparam) };

    let res = target.result.unwrap_or_else(|| {
        Err(FurinaError::NotFound(format!(
            "External monitor '{display_id}' not found"
        )))
    });
    if let Ok(applied) = res {
        if let Ok(mut guard) = ddc_cache().lock() {
            if let Some(probe) = guard
                .probes
                .iter_mut()
                .find(|p| p.device_name == target_dev)
            {
                probe.ddc_brightness = Some(applied);
            }
        }
    }
    res
}

/// Prevents unused `c_void` warning if needed by FFI alignment.
#[allow(dead_code)]
fn _unused_marker(_: *const c_void) {}
