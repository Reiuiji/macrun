//! Native ABI thunks for macOS `libSystem.B.dylib` and umbrella frameworks.
//!
//! Organized into domain subsystems:
//! - [`appkit`]: `.nib` archive loader, `.car` asset catalogs, Auto Layout, X11 menubar, AppKit SDK shims.
//! - [`audio`]: CoreAudio HAL, AudioToolbox, and CoreAudioClock.
//! - [`cf`]: CoreFoundation, Security, CoreServices, and CF extended shims.
//! - [`dispatch`]: Grand Central Dispatch (`libdispatch`) and Objective-C blocks.
//! - [`frameworks`]: Linux host library bridges (`dlopen`), Accelerate/vDSP, CoreGraphics ext, framework keys, and Tier 1/2 SDK shims.
//! - [`mach`]: Mach ports, IPC reactor, shared memory/VM, and bootstrap server.
//! - [`media`]: CoreMedia, CoreVideo, VideoToolbox, AVFoundation, and synchronized video/audio stage playback.
//! - [`net`]: BSD sockets, `getaddrinfo`/`getifaddrs` ABI translation, GSS, and mDNS/Bonjour (`dns_sd`).
//! - [`objc`]: Objective-C runtime (`libobjc.A.dylib`), selector dispatch, AppKit/Foundation classes, renderer, events, and app quirks.
//! - [`swift`]: Swift runtime ABI shims.
//! - [`sys`]: `libSystem` POSIX/pthread/spawn/VFS ABI translation, `kqueue`, `launchd`, `lzfse`, and `libc++` sync primitives.

pub mod appkit;
pub mod audio;
pub mod cf;
pub mod dispatch;
pub mod frameworks;
pub mod mach;
pub mod media;
pub mod net;
pub mod objc;
pub mod swift;
pub mod sys;

pub(crate) mod resolver;
pub(crate) mod state_map;
pub(crate) mod stubs;

#[cfg(test)]
mod tests;

// Domain module aliases kept at crate root for ergonomic internal & external imports.
pub use appkit::{car, ext as appkit_ext, layout, nib};
pub(crate) use appkit::menubar;
pub use cf::ext as cf_ext;
pub use frameworks::{
    cg_ext, framework_keys, host_bridges, tier1_ext as frameworks_tier1_ext,
    tier2_ext as frameworks_tier2_ext, vdsp,
};
pub use media::{avfoundation, video_player};
pub use net::mdns;
pub use objc::{extra as objc_extra, foundation_ext, runtime_ext as objc_runtime_ext};
pub use resolver::LibSystemResolver;
pub(crate) use state_map::{StateMap, StateSet};
pub(crate) use sys::*;
pub use sys::{
    darwin_pread, darwin_pwrite, darwin_read, darwin_write, get_executable_path, init_thread_tsd,
    kqueue, launchd, libcxx_fs, libcxx_sync, libsystem_ext, lzfse, set_darwin_argc_argv, set_process_metadata,
};
