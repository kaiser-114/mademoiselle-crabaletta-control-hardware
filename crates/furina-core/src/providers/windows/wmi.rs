#![deny(unsafe_op_in_unsafe_fn)]

use windows::core::{BSTR, HRESULT};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_MULTITHREADED, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Variant::{VARIANT, VT_BOOL, VT_BSTR, VT_I4, VT_UI1, VT_UI4};
use windows::Win32::System::Wmi::{
    IWbemClassObject, IWbemLocator, IWbemServices, WbemLocator, WBEM_FLAG_FORWARD_ONLY,
    WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_INFINITE,
};

use crate::error::{FurinaError, FurinaResult};

const RPC_C_AUTHN_WINNT: u32 = 10;
const RPC_C_AUTHZ_NONE: u32 = 0;
const RPC_E_CHANGED_MODE: HRESULT = HRESULT(-2147417850i32);

/// Battery fields queried from `root\wmi`.
#[derive(Debug, Clone, Default)]
pub struct BatteryWmiData {
    pub design_capacity_mwh: Option<u32>,
    pub full_charge_capacity_mwh: Option<u32>,
    pub remaining_capacity_mwh: Option<u32>,
    pub charge_rate_watts: Option<f32>,
    pub power_online: Option<bool>,
}

/// Internal panel brightness reading from `WmiMonitorBrightness`.
#[derive(Debug, Clone)]
pub struct WmiBrightnessInfo {
    pub instance_name: String,
    pub current_brightness: u8,
}

struct ComGuard {
    should_uninit: bool,
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            // SAFETY: Matches `CoInitializeEx` on the current thread when it succeeded.
            unsafe { CoUninitialize() };
        }
    }
}

fn init_com() -> FurinaResult<ComGuard> {
    // SAFETY: Initializes COM apartment for the current thread.
    let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    if hr == RPC_E_CHANGED_MODE {
        return Ok(ComGuard {
            should_uninit: false,
        });
    }
    hr.ok().map_err(|e| FurinaError::Provider {
        provider: "WindowsWMI".to_string(),
        message: format!("CoInitializeEx failed: {e}"),
    })?;
    Ok(ComGuard {
        should_uninit: true,
    })
}

fn connect_root_wmi() -> FurinaResult<(ComGuard, IWbemServices)> {
    let guard = init_com()?;
    // SAFETY: Creates the standard Windows `WbemLocator` COM object.
    let locator: IWbemLocator = unsafe {
        CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)
    }
    .map_err(|e| FurinaError::Provider {
        provider: "WindowsWMI".to_string(),
        message: format!("WbemLocator creation failed: {e}"),
    })?;

    let ns = BSTR::from(r"ROOT\WMI");
    // SAFETY: Connects to the local `ROOT\WMI` namespace with current user credentials.
    let services = unsafe {
        locator.ConnectServer(
            &ns,
            &BSTR::new(),
            &BSTR::new(),
            &BSTR::new(),
            0,
            &BSTR::new(),
            None,
        )
    }
    .map_err(|e| FurinaError::Provider {
        provider: "WindowsWMI".to_string(),
        message: format!("ConnectServer(ROOT\\WMI) failed: {e}"),
    })?;

    // SAFETY: Sets standard impersonation blanket so WMI queries and methods succeed.
    unsafe {
        CoSetProxyBlanket(
            &services,
            RPC_C_AUTHN_WINNT,
            RPC_C_AUTHZ_NONE,
            None,
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        )
    }
    .map_err(|e| FurinaError::Provider {
        provider: "WindowsWMI".to_string(),
        message: format!("CoSetProxyBlanket failed: {e}"),
    })?;

    Ok((guard, services))
}

fn query_first(services: &IWbemServices, wql: &str) -> Option<IWbemClassObject> {
    let lang = BSTR::from("WQL");
    let query = BSTR::from(wql);
    // SAFETY: Executes a read-only WQL query against an active `IWbemServices`.
    let enumerator = unsafe {
        services.ExecQuery(
            &lang,
            &query,
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
            None,
        )
    }
    .ok()?;

    let mut objs: [Option<IWbemClassObject>; 1] = [None];
    let mut returned = 0u32;
    // SAFETY: `objs` has length 1 and `returned` receives count (0 or 1).
    let hr = unsafe { enumerator.Next(WBEM_INFINITE, &mut objs, &mut returned) };
    if hr.is_ok() && returned == 1 {
        objs[0].take()
    } else {
        None
    }
}

fn get_prop_variant(obj: &IWbemClassObject, name: &str) -> Option<VARIANT> {
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let mut val = VARIANT::default();
    // SAFETY: `wide` is NUL-terminated UTF-16 and `val` is initialized `VARIANT::default()`.
    let hr = unsafe {
        obj.Get(
            windows::core::PCWSTR(wide.as_ptr()),
            0,
            &mut val,
            None,
            None,
        )
    };
    if hr.is_ok() {
        Some(val)
    } else {
        None
    }
}

fn variant_to_u32(v: &VARIANT) -> Option<u32> {
    // SAFETY: Reads the `vt` discriminant and matching union field from a valid `VARIANT`.
    unsafe {
        let vt = v.Anonymous.Anonymous.vt;
        if vt == VT_UI1 {
            Some(u32::from(v.Anonymous.Anonymous.Anonymous.bVal))
        } else if vt == VT_I4 {
            u32::try_from(v.Anonymous.Anonymous.Anonymous.lVal).ok()
        } else if vt == VT_UI4 {
            Some(v.Anonymous.Anonymous.Anonymous.ulVal)
        } else {
            None
        }
    }
}

fn variant_to_i32(v: &VARIANT) -> Option<i32> {
    // SAFETY: Reads the `vt` discriminant and matching union field from a valid `VARIANT`.
    unsafe {
        let vt = v.Anonymous.Anonymous.vt;
        if vt == VT_I4 {
            Some(v.Anonymous.Anonymous.Anonymous.lVal)
        } else if vt == VT_UI4 {
            Some(v.Anonymous.Anonymous.Anonymous.ulVal as i32)
        } else {
            None
        }
    }
}

fn variant_to_bool(v: &VARIANT) -> Option<bool> {
    // SAFETY: Reads `boolVal` when `vt == VT_BOOL`.
    unsafe {
        if v.Anonymous.Anonymous.vt == VT_BOOL {
            Some(v.Anonymous.Anonymous.Anonymous.boolVal.as_bool())
        } else {
            None
        }
    }
}

fn variant_to_string(v: &VARIANT) -> Option<String> {
    // SAFETY: Reads `bstrVal` when `vt == VT_BSTR`.
    unsafe {
        if v.Anonymous.Anonymous.vt == VT_BSTR {
            Some(v.Anonymous.Anonymous.Anonymous.bstrVal.to_string())
        } else {
            None
        }
    }
}

fn put_u32_param(obj: &IWbemClassObject, name: &str, value: u32) -> FurinaResult<()> {
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let mut var = VARIANT::default();
    // SAFETY: Initializes an empty `VARIANT` with `VT_I4` scalar value (`WMI` accepts `i32` for uint32/uint8 params).
    unsafe {
        let inner = &mut *var.Anonymous.Anonymous;
        inner.vt = VT_I4;
        inner.Anonymous.lVal = value as i32;
        obj.Put(windows::core::PCWSTR(wide.as_ptr()), 0, &var, 0)
    }
    .map_err(|e| FurinaError::Provider {
        provider: "WindowsWMI".to_string(),
        message: format!("Failed to set WMI parameter '{name}': {e}"),
    })
}

/// Combined WMI snapshot read over a single `ROOT\WMI` connection.
#[derive(Debug, Clone, Default)]
pub struct WmiSnapshot {
    pub internal_brightness: Option<WmiBrightnessInfo>,
    pub battery: BatteryWmiData,
    pub fan_rpms: (Option<f32>, Option<f32>),
}

/// Reads current internal panel brightness (`WmiMonitorBrightness`).
pub fn read_internal_brightness() -> Option<WmiBrightnessInfo> {
    let (_guard, services) = connect_root_wmi().ok()?;
    read_internal_brightness_on(&services)
}

fn read_internal_brightness_on(services: &IWbemServices) -> Option<WmiBrightnessInfo> {
    let obj = query_first(
        services,
        "SELECT InstanceName, CurrentBrightness FROM WmiMonitorBrightness",
    )?;
    let instance_name = get_prop_variant(&obj, "InstanceName")
        .as_ref()
        .and_then(variant_to_string)?;
    let current = get_prop_variant(&obj, "CurrentBrightness")
        .as_ref()
        .and_then(variant_to_u32)?
        .min(100) as u8;
    Some(WmiBrightnessInfo {
        instance_name,
        current_brightness: current,
    })
}

/// Sets internal panel brightness via `WmiMonitorBrightnessMethods::WmiSetBrightness`.
pub fn set_internal_brightness(percent: u8) -> FurinaResult<u8> {
    let (_guard, services) = connect_root_wmi()?;
    let inst = query_first(&services, "SELECT __PATH FROM WmiMonitorBrightnessMethods")
        .ok_or_else(|| FurinaError::Provider {
            provider: "WindowsWMI".to_string(),
            message: "WmiMonitorBrightnessMethods instance not found".to_string(),
        })?;

    let path = get_prop_variant(&inst, "__PATH")
        .as_ref()
        .and_then(variant_to_string)
        .ok_or_else(|| FurinaError::Provider {
            provider: "WindowsWMI".to_string(),
            message: "WmiMonitorBrightnessMethods __PATH missing".to_string(),
        })?;

    let class_name = BSTR::from("WmiMonitorBrightnessMethods");
    let mut class_obj: Option<IWbemClassObject> = None;
    // SAFETY: Fetches class definition for `WmiMonitorBrightnessMethods` to spawn method input params.
    unsafe {
        services.GetObject(
            &class_name,
            Default::default(),
            None,
            Some(&mut class_obj),
            None,
        )
    }
    .map_err(|e| FurinaError::Provider {
        provider: "WindowsWMI".to_string(),
        message: format!("GetObject(WmiMonitorBrightnessMethods) failed: {e}"),
    })?;

    let class_obj = class_obj.ok_or_else(|| FurinaError::Provider {
        provider: "WindowsWMI".to_string(),
        message: "WmiMonitorBrightnessMethods class object missing".to_string(),
    })?;

    let method_name = BSTR::from("WmiSetBrightness");
    let mut in_sig: Option<IWbemClassObject> = None;
    // SAFETY: Queries input signature of `WmiSetBrightness`.
    unsafe { class_obj.GetMethod(&method_name, 0, &mut in_sig, std::ptr::null_mut()) }.map_err(
        |e| FurinaError::Provider {
            provider: "WindowsWMI".to_string(),
            message: format!("GetMethod(WmiSetBrightness) failed: {e}"),
        },
    )?;

    let in_params = in_sig
        .as_ref()
        // SAFETY: Spawns an instance of the input parameter object.
        .and_then(|sig| unsafe { sig.SpawnInstance(0) }.ok())
        .ok_or_else(|| FurinaError::Provider {
            provider: "WindowsWMI".to_string(),
            message: "SpawnInstance(WmiSetBrightness) failed".to_string(),
        })?;

    put_u32_param(&in_params, "Timeout", 1)?;
    put_u32_param(&in_params, "Brightness", u32::from(percent))?;

    let obj_path = BSTR::from(path);
    // SAFETY: Invokes `WmiSetBrightness` on the verified internal panel instance.
    unsafe {
        services.ExecMethod(
            &obj_path,
            &method_name,
            Default::default(),
            None,
            &in_params,
            None,
            None,
        )
    }
    .map_err(|e| FurinaError::Provider {
        provider: "WindowsWMI".to_string(),
        message: format!("WmiSetBrightness failed: {e}"),
    })?;

    Ok(percent)
}

/// Reads battery capacity and live charge/discharge rate from `root\wmi`.
pub fn read_battery_wmi() -> BatteryWmiData {
    let Ok((_guard, services)) = connect_root_wmi() else {
        return BatteryWmiData::default();
    };
    read_battery_wmi_on(&services)
}

fn read_battery_wmi_on(services: &IWbemServices) -> BatteryWmiData {
    let design_capacity_mwh =
        query_first(services, "SELECT DesignedCapacity FROM BatteryStaticData")
            .and_then(|o| get_prop_variant(&o, "DesignedCapacity"))
            .and_then(|v| variant_to_u32(&v));

    let full_charge_capacity_mwh = query_first(
        services,
        "SELECT FullChargedCapacity FROM BatteryFullChargedCapacity",
    )
    .and_then(|o| get_prop_variant(&o, "FullChargedCapacity"))
    .and_then(|v| variant_to_u32(&v));

    let mut remaining_capacity_mwh = None;
    let mut charge_rate_watts = None;
    let mut power_online = None;

    if let Some(status) = query_first(
        services,
        "SELECT ChargeRate, DischargeRate, RemainingCapacity, PowerOnline FROM BatteryStatus",
    ) {
        remaining_capacity_mwh = get_prop_variant(&status, "RemainingCapacity")
            .as_ref()
            .and_then(variant_to_u32);
        power_online = get_prop_variant(&status, "PowerOnline")
            .as_ref()
            .and_then(variant_to_bool);
        let charge_mw = get_prop_variant(&status, "ChargeRate")
            .as_ref()
            .and_then(variant_to_i32)
            .unwrap_or(0);
        let discharge_mw = get_prop_variant(&status, "DischargeRate")
            .as_ref()
            .and_then(variant_to_i32)
            .unwrap_or(0);
        if charge_mw > 0 {
            charge_rate_watts = Some(((charge_mw as f32 / 1000.0) * 10.0).round() / 10.0);
        } else if discharge_mw > 0 {
            charge_rate_watts = Some(-(((discharge_mw as f32 / 1000.0) * 10.0).round() / 10.0));
        } else {
            charge_rate_watts = Some(0.0);
        }
    }

    BatteryWmiData {
        design_capacity_mwh,
        full_charge_capacity_mwh,
        remaining_capacity_mwh,
        charge_rate_watts,
        power_online,
    }
}

/// Strictly read-only query of `AsusAtkWmi_WMNB::DSTS(device_id)`.
///
/// Never invokes `DEVS` or mutates firmware/EC state.
pub fn read_asus_dsts(device_id: u32) -> Option<u32> {
    let (_guard, services) = connect_root_wmi().ok()?;
    read_asus_dsts_on(&services, device_id)
}

fn read_asus_dsts_on(services: &IWbemServices, device_id: u32) -> Option<u32> {
    let inst = query_first(services, "SELECT __PATH FROM AsusAtkWmi_WMNB")?;
    let path = get_prop_variant(&inst, "__PATH")
        .as_ref()
        .and_then(variant_to_string)?;

    let class_name = BSTR::from("AsusAtkWmi_WMNB");
    let mut class_obj: Option<IWbemClassObject> = None;
    // SAFETY: Retrieves `AsusAtkWmi_WMNB` WMI class definition.
    unsafe {
        services.GetObject(
            &class_name,
            Default::default(),
            None,
            Some(&mut class_obj),
            None,
        )
    }
    .ok()?;
    let class_obj = class_obj?;

    let method_name = BSTR::from("DSTS");
    let mut in_sig: Option<IWbemClassObject> = None;
    // SAFETY: Fetches `DSTS` input signature.
    unsafe { class_obj.GetMethod(&method_name, 0, &mut in_sig, std::ptr::null_mut()) }.ok()?;
    // SAFETY: Spawns `DSTS` input parameter instance.
    let in_params = unsafe { in_sig?.SpawnInstance(0) }.ok()?;
    put_u32_param(&in_params, "Device_ID", device_id).ok()?;

    let obj_path = BSTR::from(path);
    let mut out_params: Option<IWbemClassObject> = None;
    // SAFETY: Executes strictly read-only `DSTS` query on `AsusAtkWmi_WMNB`.
    unsafe {
        services.ExecMethod(
            &obj_path,
            &method_name,
            Default::default(),
            None,
            &in_params,
            Some(&mut out_params),
            None,
        )
    }
    .ok()?;

    let out = out_params?;
    let val = get_prop_variant(&out, "device_status")?;
    variant_to_u32(&val)
}

/// Reads CPU & GPU fan RPMs via read-only `AsusAtkWmi_WMNB::DSTS` when supported.
pub fn read_asus_fan_rpms() -> (Option<f32>, Option<f32>) {
    let Ok((_guard, services)) = connect_root_wmi() else {
        return (None, None);
    };
    read_asus_fan_rpms_on(&services)
}

fn read_asus_fan_rpms_on(services: &IWbemServices) -> (Option<f32>, Option<f32>) {
    let decode_rpm = |device_id: u32| -> Option<f32> {
        let status = read_asus_dsts_on(services, device_id)?;
        let present = (status & 0x0001_0000) != 0;
        if !present || status == 0xFFFF_FFFE {
            return None;
        }
        let raw = status & 0xFFFF;
        Some((raw * 100) as f32)
    };
    (decode_rpm(0x0011_0013), decode_rpm(0x0011_0014))
}

/// Reads internal brightness, battery WMI, and ASUS fan RPMs over one shared WMI connection.
pub fn read_wmi_snapshot() -> WmiSnapshot {
    let Ok((_guard, services)) = connect_root_wmi() else {
        return WmiSnapshot::default();
    };
    WmiSnapshot {
        internal_brightness: read_internal_brightness_on(&services),
        battery: read_battery_wmi_on(&services),
        fan_rpms: read_asus_fan_rpms_on(&services),
    }
}
