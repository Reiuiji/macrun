//! Userspace Mach-O dynamic linker, runtime `dlopen`/`dlsym`/`dladdr`, and `.app` bundle resolver.

pub mod bundle;
pub mod crash;
pub mod loader;
pub mod runtime;
pub mod unwind;

pub use bundle::{AppBundleInfo, resolve_app_bundle};
pub use loader::{
    ExecRange, LoadedProcess, MappedImage, SymbolResolver, TransitiveAudit,
    audit_transitive_symbols, darwin_tlv_get_addr, is_macho_file, is_system_dylib,
    load_macho_process, load_macho_process_with_prefix, resolve_prefix_system_macho,
};
pub use runtime::{
    DarwinDlInfo, init_runtime, rt_dladdr, rt_dlclose, rt_dlerror, rt_dlopen, rt_dlsym,
    rt_dyld_get_image_header, rt_dyld_get_image_name, rt_dyld_get_image_vmaddr_slide,
    rt_dyld_image_count, try_rt_dladdr, try_rt_dladdr_with_slide,
};
