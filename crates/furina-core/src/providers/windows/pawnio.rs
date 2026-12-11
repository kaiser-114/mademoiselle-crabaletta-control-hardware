#![deny(unsafe_op_in_unsafe_fn)]

use std::ffi::CString;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::null_mut;

use windows::core::{HRESULT, PCSTR, PCWSTR};
use windows::Win32::Foundation::{FreeLibrary, HANDLE, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryA, LoadLibraryW};

use crate::error::{FurinaError, FurinaResult};

const INTEL_MSR_BIN: &[u8] = include_bytes!("../../../assets/pawnio/IntelMSR.bin");
const PAWNIO_DEFAULT_DLL: &str = r"C:\Program Files\PawnIO\PawnIOLib.dll";

const MSR_IA32_TEMPERATURE_TARGET: u32 = 0x0000_01a2;
const MSR_IA32_PACKAGE_THERM_STATUS: u32 = 0x0000_01b1;
const MSR_RAPL_POWER_UNIT: u32 = 0x0000_0606;
const MSR_PKG_POWER_LIMIT: u32 = 0x0000_0610;

type FnPawnIoOpen = unsafe extern "system" fn(*mut HANDLE) -> HRESULT;
type FnPawnIoLoad = unsafe extern "system" fn(HANDLE, *const u8, usize) -> HRESULT;
type FnPawnIoExecute = unsafe extern "system" fn(
    HANDLE,
    PCSTR,
    *const u64,
    usize,
    *mut u64,
    usize,
    *mut usize,
) -> HRESULT;
type FnPawnIoClose = unsafe extern "system" fn(HANDLE) -> HRESULT;

/// Safe wrapper around the signed `PawnIO` kernel driver (`PawnIOLib.dll` + `IntelMSR.bin`).
pub struct PawnIoIntelMsr {
    module: HMODULE,
    handle: HANDLE,
    fn_execute: FnPawnIoExecute,
    fn_close: FnPawnIoClose,
}

// SAFETY: `PawnIoIntelMsr` is guarded by a `Mutex` in `WindowsHardwareProvider` and holds Win32 handles.
unsafe impl Send for PawnIoIntelMsr {}

impl Drop for PawnIoIntelMsr {
    fn drop(&mut self) {
        if !self.handle.is_invalid() {
            // SAFETY: `self.handle` was opened by `pawnio_open` and is closed once on drop.
            unsafe {
                let _ = (self.fn_close)(self.handle);
            }
        }
        if !self.module.is_invalid() {
            // SAFETY: `self.module` was loaded by `LoadLibrary*` and is freed after `pawnio_close`.
            unsafe {
                let _ = FreeLibrary(self.module);
            }
        }
    }
}

fn load_pawnio_library() -> Option<HMODULE> {
    if Path::new(PAWNIO_DEFAULT_DLL).exists() {
        let wide: Vec<u16> = std::ffi::OsStr::new(PAWNIO_DEFAULT_DLL)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: `wide` is a NUL-terminated UTF-16 DLL path.
        if let Ok(module) = unsafe { LoadLibraryW(PCWSTR(wide.as_ptr())) } {
            return Some(module);
        }
    }
    // SAFETY: Fallback to standard DLL search path for `PawnIOLib.dll`.
    unsafe { LoadLibraryA(PCSTR(c"PawnIOLib.dll".as_ptr().cast())) }.ok()
}

/// Checks whether `PawnIOLib.dll` is installed on this machine.
pub fn is_pawnio_installed() -> bool {
    Path::new(PAWNIO_DEFAULT_DLL).exists()
}

impl PawnIoIntelMsr {
    /// Dynamically loads `PawnIOLib.dll`, opens `PawnIO`, and loads the `IntelMSR` module.
    pub fn open() -> FurinaResult<Self> {
        let module = load_pawnio_library().ok_or_else(|| FurinaError::Provider {
            provider: "PawnIO".to_string(),
            message: "PawnIOLib.dll not found. Install PawnIO to enable IntelMSR.".to_string(),
        })?;

        // SAFETY: Resolving exported C ABI symbols from `PawnIOLib.dll`.
        let resolve =
            |name: &'static std::ffi::CStr| -> FurinaResult<unsafe extern "system" fn() -> isize> {
                unsafe { GetProcAddress(module, PCSTR(name.as_ptr().cast())) }.ok_or_else(|| {
                    FurinaError::Provider {
                        provider: "PawnIO".to_string(),
                        message: format!("Missing export {:?} in PawnIOLib.dll", name),
                    }
                })
            };

        let (fn_open, fn_load, fn_execute, fn_close): (
            FnPawnIoOpen,
            FnPawnIoLoad,
            FnPawnIoExecute,
            FnPawnIoClose,
        ) = match (
            resolve(c"pawnio_open"),
            resolve(c"pawnio_load"),
            resolve(c"pawnio_execute"),
            resolve(c"pawnio_close"),
        ) {
            (Ok(p_open), Ok(p_load), Ok(p_exec), Ok(p_close)) => unsafe {
                // SAFETY: Each resolved symbol matches the exact `PawnIOLib.h` signature.
                (
                    std::mem::transmute_copy(&p_open),
                    std::mem::transmute_copy(&p_load),
                    std::mem::transmute_copy(&p_exec),
                    std::mem::transmute_copy(&p_close),
                )
            },
            (Err(e), _, _, _) | (_, Err(e), _, _) | (_, _, Err(e), _) | (_, _, _, Err(e)) => {
                // SAFETY: `module` was loaded above and is freed on error.
                unsafe {
                    let _ = FreeLibrary(module);
                }
                return Err(e);
            }
        };

        let mut handle = HANDLE::default();
        // SAFETY: `handle` is stack-allocated and receives the opened PawnIO executor handle.
        let hr_open = unsafe { fn_open(&mut handle) };
        if hr_open.is_err() || handle.is_invalid() {
            // SAFETY: Frees `module` because `pawnio_open` failed.
            unsafe {
                let _ = FreeLibrary(module);
            }
            return Err(FurinaError::Provider {
                provider: "PawnIO".to_string(),
                message: format!(
                    "pawnio_open failed (HRESULT 0x{:08X}); Administrator privileges may be required.",
                    hr_open.0 as u32
                ),
            });
        }

        // SAFETY: `handle` is valid and `INTEL_MSR_BIN` is a static valid PawnIO module blob.
        let hr_load = unsafe { fn_load(handle, INTEL_MSR_BIN.as_ptr(), INTEL_MSR_BIN.len()) };
        if hr_load.is_err() {
            // SAFETY: Closes opened `handle` and frees `module` on `pawnio_load` failure.
            unsafe {
                let _ = fn_close(handle);
                let _ = FreeLibrary(module);
            }
            return Err(FurinaError::Provider {
                provider: "PawnIO".to_string(),
                message: format!(
                    "pawnio_load(IntelMSR) failed (HRESULT 0x{:08X})",
                    hr_load.0 as u32
                ),
            });
        }

        Ok(Self {
            module,
            handle,
            fn_execute,
            fn_close,
        })
    }

    pub fn read_msr(&self, msr: u32) -> FurinaResult<u64> {
        let name = CString::new("ioctl_read_msr").expect("static cstr");
        let input = [u64::from(msr)];
        let mut output = [0u64; 1];
        let mut returned = 0usize;

        // SAFETY: `self.handle` is valid and `input`/`output` match `DEFINE_IOCTL_SIZED(ioctl_read_msr, 1, 1)`.
        let hr = unsafe {
            (self.fn_execute)(
                self.handle,
                PCSTR(name.as_ptr().cast()),
                input.as_ptr(),
                input.len(),
                output.as_mut_ptr(),
                output.len(),
                &mut returned,
            )
        };
        if hr.is_err() || returned < 1 {
            return Err(FurinaError::Provider {
                provider: "PawnIO".to_string(),
                message: format!(
                    "ioctl_read_msr(0x{msr:X}) failed (HRESULT 0x{:08X})",
                    hr.0 as u32
                ),
            });
        }
        Ok(output[0])
    }

    pub fn write_msr(&self, msr: u32, value: u64) -> FurinaResult<()> {
        let name = CString::new("ioctl_write_msr").expect("static cstr");
        let input = [u64::from(msr), value];
        let mut returned = 0usize;

        // SAFETY: `self.handle` is valid and `input` matches `DEFINE_IOCTL_SIZED(ioctl_write_msr, 2, 0)`.
        let hr = unsafe {
            (self.fn_execute)(
                self.handle,
                PCSTR(name.as_ptr().cast()),
                input.as_ptr(),
                input.len(),
                null_mut(),
                0,
                &mut returned,
            )
        };
        if hr.is_err() {
            return Err(FurinaError::Provider {
                provider: "PawnIO".to_string(),
                message: format!(
                    "ioctl_write_msr(0x{msr:X}) failed (HRESULT 0x{:08X})",
                    hr.0 as u32
                ),
            });
        }
        Ok(())
    }

    /// Reads Intel Package Temperature (`TjMax - DigitalReadout`) via `0x1A2` and `0x1B1`.
    pub fn read_package_temp_c(&self) -> Option<f32> {
        let target = self.read_msr(MSR_IA32_TEMPERATURE_TARGET).ok()?;
        let status = self.read_msr(MSR_IA32_PACKAGE_THERM_STATUS).ok()?;
        if (status & (1u64 << 31)) == 0 {
            return None;
        }
        let tj_max_raw = ((target >> 16) & 0xFF) as f32;
        let tj_max = if tj_max_raw > 0.0 { tj_max_raw } else { 100.0 };
        let readout = ((status >> 16) & 0x7F) as f32;
        let temp = tj_max - readout;
        (10.0..=115.0).contains(&temp).then_some(temp)
    }

    /// Reads `(pl1_watts, pl2_watts, is_locked)` from `MSR_RAPL_POWER_UNIT` + `MSR_PKG_POWER_LIMIT`.
    pub fn read_power_limits_watts(&self) -> FurinaResult<(f32, f32, bool)> {
        let unit_raw = self.read_msr(MSR_RAPL_POWER_UNIT)?;
        let power_unit = 1.0_f32 / (1u32 << (unit_raw & 0xF)) as f32;

        let limit_raw = self.read_msr(MSR_PKG_POWER_LIMIT)?;
        let pl1_raw = (limit_raw & 0x7FFF) as f32;
        let pl2_raw = ((limit_raw >> 32) & 0x7FFF) as f32;
        let locked = (limit_raw & (1u64 << 63)) != 0;
        Ok((
            (pl1_raw * power_unit * 10.0).round() / 10.0,
            (pl2_raw * power_unit * 10.0).round() / 10.0,
            locked,
        ))
    }

    /// Read-modify-writes `MSR_PKG_POWER_LIMIT` (`0x610`) with validated PL1/PL2 watt limits.
    pub fn set_package_power_limits_watts(
        &self,
        pl1_watts: u16,
        pl2_watts: u16,
    ) -> FurinaResult<()> {
        let pl1 = pl1_watts.clamp(10, 115);
        let pl2 = pl2_watts.clamp(pl1, 135);

        let unit_raw = self.read_msr(MSR_RAPL_POWER_UNIT)?;
        let power_unit = 1.0_f64 / f64::from(1u32 << (unit_raw & 0xF));

        let current = self.read_msr(MSR_PKG_POWER_LIMIT)?;
        if (current & (1u64 << 63)) != 0 {
            return Err(FurinaError::CapabilityBlocked {
                capability: "cpu.power_limit.write".to_string(),
                reason: "MSR_PKG_POWER_LIMIT (0x610) is locked by BIOS/firmware.".to_string(),
            });
        }

        let pl1_ticks = ((f64::from(pl1) / power_unit).round() as u64).min(0x7FFF);
        let pl2_ticks = ((f64::from(pl2) / power_unit).round() as u64).min(0x7FFF);

        let mask = 0x7FFFu64 | (1u64 << 15) | (0x7FFFu64 << 32) | (1u64 << 47);
        let updated =
            (current & !mask) | pl1_ticks | (1u64 << 15) | (pl2_ticks << 32) | (1u64 << 47);

        self.write_msr(MSR_PKG_POWER_LIMIT, updated)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_pawnio_intel_msr_if_installed_and_permitted() {
        if !is_pawnio_installed() {
            return;
        }
        if let Ok(msr) = PawnIoIntelMsr::open() {
            let temp = msr.read_package_temp_c();
            assert!(temp.is_some());
            let (pl1, pl2, _locked) = msr
                .read_power_limits_watts()
                .expect("read_power_limits_watts");
            assert!(pl1 > 0.0 && pl2 >= pl1);
        }
    }
}
