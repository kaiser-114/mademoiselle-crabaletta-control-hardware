# Furina Control Center — Project Rules

- Read `docs/DESIGN_ARCHITECTURE.md` and `docs/IMPLEMENTATION_PLAN.md` before making architectural changes.
- Read `docs/HARDWARE_CAPABILITY_MATRIX.md` before adding or enabling any hardware control.
- Never fake unsupported hardware features: mark mock mode clearly as `DEMO` and unverified controls as `UNKNOWN` / `UNSUPPORTED`.
- Never write raw Embedded Controller (EC) registers, MSRs, PCI config, or firmware memory.
- Keep UI components decoupled from Windows APIs; all hardware access and validation live in Rust.
- Run `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test`, `npm test`, and `npm run build` before marking a stage complete.
