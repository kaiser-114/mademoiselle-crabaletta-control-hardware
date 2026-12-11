use std::sync::{Arc, Mutex};

use crate::domain::capability::{CapabilityStatus, DeviceCapabilities};
use crate::error::{FurinaError, FurinaResult};
use crate::providers::traits::CapabilityProvider;

/// Holds discovered hardware capabilities (discovered lazily on first use) and enforces gating.
pub struct CapabilityRegistry {
    snapshot: Mutex<Option<DeviceCapabilities>>,
    provider: Option<Arc<dyn CapabilityProvider>>,
}

impl CapabilityRegistry {
    pub fn new(initial: DeviceCapabilities) -> Self {
        Self {
            snapshot: Mutex::new(Some(initial)),
            provider: None,
        }
    }

    pub fn lazy(provider: Arc<dyn CapabilityProvider>) -> Self {
        Self {
            snapshot: Mutex::new(None),
            provider: Some(provider),
        }
    }

    fn with_snapshot<T>(
        &self,
        f: impl FnOnce(&DeviceCapabilities) -> FurinaResult<T>,
    ) -> FurinaResult<T> {
        let mut guard = self
            .snapshot
            .lock()
            .map_err(|_| FurinaError::Internal("Capability registry lock poisoned".to_string()))?;

        if guard.is_none() {
            if let Some(provider) = &self.provider {
                *guard = Some(provider.discover_capabilities()?);
            } else {
                return Err(FurinaError::Internal(
                    "Capability registry uninitialized".to_string(),
                ));
            }
        }

        let caps = guard
            .as_ref()
            .ok_or_else(|| FurinaError::Internal("Capability registry empty".to_string()))?;
        f(caps)
    }

    pub fn get_all(&self) -> FurinaResult<DeviceCapabilities> {
        self.with_snapshot(|caps| Ok(caps.clone()))
    }

    pub fn replace(&self, next: DeviceCapabilities) -> FurinaResult<()> {
        let mut guard = self
            .snapshot
            .lock()
            .map_err(|_| FurinaError::Internal("Capability registry lock poisoned".to_string()))?;
        *guard = Some(next);
        Ok(())
    }

    /// Re-runs capability discovery from the underlying provider if present.
    pub fn refresh(&self) -> FurinaResult<()> {
        let Some(provider) = &self.provider else {
            return Ok(());
        };
        let next = provider.discover_capabilities()?;
        self.replace(next)
    }

    /// Blocks any write operation whose capability is not marked controllable.
    pub fn require_controllable(&self, capability_id: &str) -> FurinaResult<()> {
        self.with_snapshot(|caps| {
            let Some(entry) = caps.find(capability_id) else {
                return Err(FurinaError::CapabilityBlocked {
                    capability: capability_id.to_string(),
                    reason: "Capability has not been discovered on this host.".to_string(),
                });
            };

            if !entry.controllable
                || matches!(
                    entry.status,
                    CapabilityStatus::Unsupported
                        | CapabilityStatus::Unknown
                        | CapabilityStatus::PermissionRequired
                        | CapabilityStatus::Error
                )
            {
                return Err(FurinaError::CapabilityBlocked {
                    capability: capability_id.to_string(),
                    reason: entry.reason.clone(),
                });
            }

            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::mock::MockHardwareProvider;

    #[test]
    fn blocks_unverified_and_unsupported_capabilities() {
        let mock = MockHardwareProvider::new();
        let registry = CapabilityRegistry::new(mock.discover_capabilities().expect("caps"));

        assert!(registry
            .require_controllable("cpu.power_policy.write")
            .is_ok());
        assert!(matches!(
            registry.require_controllable("fan.curve.write"),
            Err(FurinaError::CapabilityBlocked { .. })
        ));
        assert!(matches!(
            registry.require_controllable("battery.charge_limit.write"),
            Err(FurinaError::CapabilityBlocked { .. })
        ));
    }
}
