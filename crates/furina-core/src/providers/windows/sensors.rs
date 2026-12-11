#![deny(unsafe_op_in_unsafe_fn)]

use std::ffi::c_void;

use windows::core::PCWSTR;
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterValue,
    PdhOpenQueryW, PDH_FMT_COUNTERVALUE, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
};
use windows::Win32::System::Power::{
    CallNtPowerInformation, ProcessorInformation, PROCESSOR_POWER_INFORMATION,
};

#[derive(Debug, Clone, Default)]
pub struct CpuKernelTelemetry {
    pub cpu_temp_c: Option<f32>,
    pub cpu_clock_mhz: Option<f32>,
    pub cpu_power_watts: Option<f32>,
}

/// Reads nominal processor base clock (`MaxMhz`) from `intelppm.sys` via `CallNtPowerInformation`.
pub fn read_processor_base_mhz() -> Option<u32> {
    let cpu_count = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .max(1);
    let mut info = vec![PROCESSOR_POWER_INFORMATION::default(); cpu_count];
    let byte_len =
        u32::try_from(info.len() * std::mem::size_of::<PROCESSOR_POWER_INFORMATION>()).unwrap_or(0);
    if byte_len == 0 {
        return None;
    }

    // SAFETY: `info` is a stack-owned mutable buffer sized to `cpu_count` `PROCESSOR_POWER_INFORMATION` structs.
    let status = unsafe {
        CallNtPowerInformation(
            ProcessorInformation,
            None,
            0,
            Some(info.as_mut_ptr().cast::<c_void>()),
            byte_len,
        )
    };
    if status.0 != 0 {
        return None;
    }

    info.first().map(|p| p.MaxMhz).filter(|&mhz| mhz > 0)
}

/// Lazy PDH sensor reader backed by signed Windows kernel drivers (`intelppm`, `IntelPMT`, `ACPI`).
pub struct PdhSensorReader {
    query: PDH_HQUERY,
    perf_counter: Option<PDH_HCOUNTER>,
    rapl_counter: Option<PDH_HCOUNTER>,
    temp_counter: Option<PDH_HCOUNTER>,
    base_mhz: Option<u32>,
}

// SAFETY: Access to `PdhSensorReader` is serialized by `Mutex<Option<PdhSensorReader>>` in `WindowsHardwareProvider`.
unsafe impl Send for PdhSensorReader {}

impl Drop for PdhSensorReader {
    fn drop(&mut self) {
        if !self.query.is_invalid() {
            // SAFETY: `self.query` was opened by `PdhOpenQueryW` and is closed once on drop.
            unsafe {
                let _ = PdhCloseQuery(self.query);
            }
        }
    }
}

fn add_english_counter(query: PDH_HQUERY, path: &str) -> Option<PDH_HCOUNTER> {
    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let mut counter = PDH_HCOUNTER::default();
    // SAFETY: `query` is an open PDH query and `wide` is a NUL-terminated UTF-16 counter path.
    let status = unsafe { PdhAddEnglishCounterW(query, PCWSTR(wide.as_ptr()), 0, &mut counter) };
    if status == 0 && !counter.is_invalid() {
        Some(counter)
    } else {
        None
    }
}

fn read_double_counter(counter: PDH_HCOUNTER) -> Option<f64> {
    let mut value = PDH_FMT_COUNTERVALUE::default();
    // SAFETY: `counter` belongs to the collected query and `value` is stack-allocated.
    let status = unsafe { PdhGetFormattedCounterValue(counter, PDH_FMT_DOUBLE, None, &mut value) };
    if status != 0 || value.CStatus != 0 {
        return None;
    }
    // SAFETY: `PDH_FMT_DOUBLE` populates `Anonymous.doubleValue`.
    let v = unsafe { value.Anonymous.doubleValue };
    v.is_finite().then_some(v)
}

impl PdhSensorReader {
    /// Opens a single PDH query and primes baseline samples for rate-based counters.
    pub fn open() -> Option<Self> {
        let mut query = PDH_HQUERY::default();
        // SAFETY: `query` receives the opened PDH query handle.
        if unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) } != 0 || query.is_invalid() {
            return None;
        }

        let perf_counter = add_english_counter(
            query,
            r"\Processor Information(_Total)\% Processor Performance",
        );
        let rapl_counter = add_english_counter(query, r"\Energy Meter(rapl_package0_pkg)\Power");
        let temp_counter =
            add_english_counter(query, r"\Thermal Zone Information(\_tz.thrm)\Temperature")
                .or_else(|| {
                    add_english_counter(query, r"\Thermal Zone Information(\_tz.thm2)\Temperature")
                });

        if perf_counter.is_none() && rapl_counter.is_none() && temp_counter.is_none() {
            // SAFETY: Closes unused query handle before returning `None`.
            unsafe {
                let _ = PdhCloseQuery(query);
            }
            return None;
        }

        // Prime initial baseline so the next sample can compute rate-based % perf & Energy Meter power.
        // SAFETY: `query` is a valid open PDH query handle.
        unsafe {
            let _ = PdhCollectQueryData(query);
        }

        Some(Self {
            query,
            perf_counter,
            rapl_counter,
            temp_counter,
            base_mhz: read_processor_base_mhz(),
        })
    }

    /// Collects fresh PDH samples and converts them to °C, MHz, and Watts.
    pub fn sample(&self) -> CpuKernelTelemetry {
        // SAFETY: `self.query` is a valid open PDH query handle.
        if unsafe { PdhCollectQueryData(self.query) } != 0 {
            return CpuKernelTelemetry::default();
        }

        let cpu_clock_mhz = self.perf_counter.and_then(|c| {
            let pct = read_double_counter(c)?;
            let base = f64::from(self.base_mhz?);
            let mhz = (base * (pct / 100.0)).round() as f32;
            (mhz > 0.0).then_some(mhz)
        });

        let cpu_power_watts = self.rapl_counter.and_then(|c| {
            let mw = read_double_counter(c)?;
            let watts = ((mw / 1000.0) * 10.0).round() as f32 / 10.0;
            (0.0..=250.0).contains(&watts).then_some(watts)
        });

        let cpu_temp_c = self.temp_counter.and_then(|c| {
            let kelvin = read_double_counter(c)?;
            let celsius = ((kelvin - 273.15) * 10.0).round() as f32 / 10.0;
            (10.0..=115.0).contains(&celsius).then_some(celsius)
        });

        CpuKernelTelemetry {
            cpu_temp_c,
            cpu_clock_mhz,
            cpu_power_watts,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_live_kernel_pdh_cpu_sensors() {
        let base_mhz = read_processor_base_mhz();
        assert!(base_mhz.is_some());

        let reader = PdhSensorReader::open().expect("PDH sensor query should open on Windows");
        std::thread::sleep(std::time::Duration::from_millis(120));
        let sample = reader.sample();
        assert!(
            sample.cpu_clock_mhz.is_some()
                || sample.cpu_temp_c.is_some()
                || sample.cpu_power_watts.is_some()
        );
    }
}
