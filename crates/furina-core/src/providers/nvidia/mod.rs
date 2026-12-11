#![deny(unsafe_op_in_unsafe_fn)]

use std::ffi::{c_char, c_int, c_uint, c_void};
use std::ptr::null_mut;
use std::sync::Mutex;

use windows::core::PCSTR;
use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryA};

const NVML_SUCCESS: c_int = 0;
const NVML_TEMPERATURE_GPU: c_uint = 0;
const NVML_CLOCK_GRAPHICS: c_uint = 0;

#[repr(C)]
#[derive(Default)]
struct NvmlUtilization {
    gpu: c_uint,
    memory: c_uint,
}

type NvmlDevice = *mut c_void;
type FnNvmlInit = unsafe extern "C" fn() -> c_int;
type FnNvmlShutdown = unsafe extern "C" fn() -> c_int;
type FnNvmlDeviceGetHandleByIndex = unsafe extern "C" fn(c_uint, *mut NvmlDevice) -> c_int;
type FnNvmlDeviceGetTemperature = unsafe extern "C" fn(NvmlDevice, c_uint, *mut c_uint) -> c_int;
type FnNvmlDeviceGetUtilizationRates =
    unsafe extern "C" fn(NvmlDevice, *mut NvmlUtilization) -> c_int;
type FnNvmlDeviceGetClockInfo = unsafe extern "C" fn(NvmlDevice, c_uint, *mut c_uint) -> c_int;
type FnNvmlDeviceGetPowerUsage = unsafe extern "C" fn(NvmlDevice, *mut c_uint) -> c_int;

/// Live telemetry values obtained from NVIDIA `nvml.dll`.
#[derive(Debug, Clone)]
pub struct NvmlTelemetry {
    pub temp_c: Option<f32>,
    pub usage_percent: Option<f32>,
    pub clock_mhz: Option<f32>,
    pub power_watts: Option<f32>,
}

struct NvmlHandle {
    module: HMODULE,
    shutdown: FnNvmlShutdown,
    get_handle: FnNvmlDeviceGetHandleByIndex,
    get_temp: FnNvmlDeviceGetTemperature,
    get_util: FnNvmlDeviceGetUtilizationRates,
    get_clock: FnNvmlDeviceGetClockInfo,
    get_power: FnNvmlDeviceGetPowerUsage,
}

// SAFETY: NVML C library APIs are thread-safe when serialized by our Mutex.
unsafe impl Send for NvmlHandle {}

impl Drop for NvmlHandle {
    fn drop(&mut self) {
        // SAFETY: `shutdown` is a valid `nvmlShutdown` function pointer resolved from `module`.
        unsafe {
            let _ = (self.shutdown)();
            let _ = FreeLibrary(self.module);
        }
    }
}

struct NvmlState {
    loaded_once: bool,
    handle: Option<NvmlHandle>,
}

/// Safe wrapper around dynamically loaded `nvml.dll` (loaded lazily on first read).
pub struct NvmlReader {
    inner: Mutex<NvmlState>,
}

impl Default for NvmlReader {
    fn default() -> Self {
        Self::new()
    }
}

impl NvmlReader {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(NvmlState {
                loaded_once: false,
                handle: None,
            }),
        }
    }

    fn ensure_loaded(state: &mut NvmlState) {
        if !state.loaded_once {
            state.loaded_once = true;
            state.handle = Self::try_load();
        }
    }

    pub fn is_available(&self) -> bool {
        self.inner
            .lock()
            .map(|mut g| {
                Self::ensure_loaded(&mut g);
                g.handle.is_some()
            })
            .unwrap_or(false)
    }

    fn try_load() -> Option<NvmlHandle> {
        // SAFETY: `LoadLibraryA` loads `nvml.dll` from the standard Windows System32 search path.
        let module = unsafe { LoadLibraryA(PCSTR(c"nvml.dll".as_ptr().cast())) }.ok()?;

        unsafe fn load_sym<T>(module: HMODULE, name: &'static std::ffi::CStr) -> Option<T> {
            // SAFETY: `module` is valid and `name` is NUL-terminated; `GetProcAddress` returns
            // an exact-signature C function pointer matching `T` or None.
            let proc = unsafe { GetProcAddress(module, PCSTR(name.as_ptr().cast())) }?;
            // SAFETY: Caller specifies the exact C ABI function pointer type `T`.
            Some(unsafe { std::mem::transmute_copy(&proc) })
        }

        // SAFETY: Each symbol name matches NVIDIA's documented NVML C ABI.
        let init: Option<FnNvmlInit> = unsafe { load_sym(module, c"nvmlInit_v2") };
        let shutdown: Option<FnNvmlShutdown> = unsafe { load_sym(module, c"nvmlShutdown") };
        let get_handle: Option<FnNvmlDeviceGetHandleByIndex> =
            unsafe { load_sym(module, c"nvmlDeviceGetHandleByIndex_v2") };
        let get_temp: Option<FnNvmlDeviceGetTemperature> =
            unsafe { load_sym(module, c"nvmlDeviceGetTemperature") };
        let get_util: Option<FnNvmlDeviceGetUtilizationRates> =
            unsafe { load_sym(module, c"nvmlDeviceGetUtilizationRates") };
        let get_clock: Option<FnNvmlDeviceGetClockInfo> =
            unsafe { load_sym(module, c"nvmlDeviceGetClockInfo") };
        let get_power: Option<FnNvmlDeviceGetPowerUsage> =
            unsafe { load_sym(module, c"nvmlDeviceGetPowerUsage") };

        let (
            Some(init),
            Some(shutdown),
            Some(get_handle),
            Some(get_temp),
            Some(get_util),
            Some(get_clock),
            Some(get_power),
        ) = (
            init, shutdown, get_handle, get_temp, get_util, get_clock, get_power,
        )
        else {
            // SAFETY: `module` was loaded above and not wrapped in `NvmlHandle`.
            unsafe {
                let _ = FreeLibrary(module);
            }
            return None;
        };

        // SAFETY: `nvmlInit_v2` takes no arguments and returns `NVML_SUCCESS` (0) on success.
        let rc = unsafe { init() };
        if rc != NVML_SUCCESS {
            // SAFETY: `module` must be freed when NVML initialization fails.
            unsafe {
                let _ = FreeLibrary(module);
            }
            return None;
        }

        let _ = c_char::MIN;
        Some(NvmlHandle {
            module,
            shutdown,
            get_handle,
            get_temp,
            get_util,
            get_clock,
            get_power,
        })
    }

    pub fn read_telemetry(&self) -> Option<NvmlTelemetry> {
        let mut guard = self.inner.lock().ok()?;
        Self::ensure_loaded(&mut guard);
        let handle = guard.handle.as_ref()?;

        let mut device: NvmlDevice = null_mut();
        // SAFETY: `device` is a valid out-pointer for NVML GPU index 0.
        if unsafe { (handle.get_handle)(0, &mut device) } != NVML_SUCCESS || device.is_null() {
            return None;
        }

        let mut temp: c_uint = 0;
        // SAFETY: `device` is a valid NVML device handle and `temp` is an initialized u32 out-ptr.
        let temp_c = (unsafe { (handle.get_temp)(device, NVML_TEMPERATURE_GPU, &mut temp) }
            == NVML_SUCCESS)
            .then_some(temp as f32);

        let mut util = NvmlUtilization::default();
        // SAFETY: `util` is `#[repr(C)]` matching `nvmlUtilization_t`.
        let usage_percent = (unsafe { (handle.get_util)(device, &mut util) } == NVML_SUCCESS)
            .then_some(util.gpu as f32);

        let mut clock: c_uint = 0;
        // SAFETY: `clock` is an initialized u32 out-ptr.
        let clock_mhz = (unsafe { (handle.get_clock)(device, NVML_CLOCK_GRAPHICS, &mut clock) }
            == NVML_SUCCESS)
            .then_some(clock as f32);

        let mut power_mw: c_uint = 0;
        // SAFETY: `power_mw` receives milliwatts from NVML.
        let power_watts = (unsafe { (handle.get_power)(device, &mut power_mw) } == NVML_SUCCESS)
            .then_some(((power_mw as f32 / 1000.0) * 10.0).round() / 10.0);

        Some(NvmlTelemetry {
            temp_c,
            usage_percent,
            clock_mhz,
            power_watts,
        })
    }
}
