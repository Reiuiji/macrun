//! Execution backends for running loaded Mach-O processes on Linux.

pub mod arm64;
#[cfg(target_arch = "x86_64")]
pub mod x86_64_sud;

use std::path::PathBuf;

use darwin_dyld::ExecRange;

#[derive(Debug, Clone)]
pub struct LaunchPlan {
    pub main_path: PathBuf,
    pub main_base: usize,
    pub entry_addr: Option<usize>,
    pub exec_ranges: Vec<ExecRange>,
    pub init_funcs: Vec<usize>,
    pub is_unixthread: bool,
}

/// Architecture-neutral execution backend interface.
pub trait ExecutionBackend {
    fn cpu_type(&self) -> u32;
    fn name(&self) -> &'static str;
    fn run(&self, plan: &LaunchPlan, args: &[String], env: &[String]) -> Result<i32, String>;
}
