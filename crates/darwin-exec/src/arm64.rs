//! Placeholder seam for future Apple Silicon (arm64) Mach-O execution backend.

use darwin_macho::CPU_TYPE_ARM64;

use crate::{ExecutionBackend, LaunchPlan};

pub struct Arm64Backend;

impl ExecutionBackend for Arm64Backend {
    fn cpu_type(&self) -> u32 {
        CPU_TYPE_ARM64
    }

    fn name(&self) -> &'static str {
        "arm64 (unimplemented translator seam)"
    }

    fn run(&self, _plan: &LaunchPlan, _args: &[String], _env: &[String]) -> Result<i32, String> {
        Err(
            "arm64 Mach-O execution backend is not implemented yet on x86_64 host. \
             (Mach-O/Fat parsing and DarwinSyscall::from_arm64 are ready; plug a CPU emulator/JIT here.)"
                .to_string(),
        )
    }
}
