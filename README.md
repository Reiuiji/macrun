# `macrun` — Pure-Userspace macOS ABI Translator & Bottles/Lutris Runner for Linux

`macrun` runs macOS Mach-O binaries and `.app` bundles directly on Linux without a VM or kernel module, and plugs into **Bottles** and **Lutris** as a drop-in Wine-compatible runner (`macrun-0.1`).

## Architecture

```
crates/
├── darwin-macho/   # 64-bit Mach-O & Universal/Fat parser, LC_DYLD_INFO_ONLY, LC_DYLD_CHAINED_FIXUPS (incl. multi-chain), export trie
├── darwin-abi/     # Architecture-neutral Darwin <-> Linux errno, open/mmap/fcntl/signal flags, stat64, BSD/Mach/MDEP numbers
├── darwin-sys/     # Pure-userspace Darwin kernel emulator (BSD syscalls, Mach traps/ports/VM/timebase, sysctl, prefix-aware VFS)
├── darwin-dyld/    # Two-phase transitive dylib loader, dlopen/dlsym/dladdr, chained fixups, __unwind_info -> DWARF .eh_frame, TLV trampoline, .app resolver
├── darwin-gui/     # Dynamic libX11/XWayland windowing, input event capture, & BGRA pixel presenter (CoreGraphics, IOSurface, CoreText, Pasteboard, CoreVideo, IOKit)
├── darwin-libs/    # 550+ native thunks (libSystem, ObjC2 msgSend/super2 + NSEvent/CALayer dispatch, toll-free CF, GCD, Darwin rune/setjmp, C++ ABI) + host libz/libm/libc++/libgcc_s bridge
├── darwin-exec/    # ExecutionBackend trait + x86_64 native Linux SUD backend (COMM_PAGE, %gs TSD, symbolized crash backtracer) + arm64 seam
├── darwin-prefix/  # macOS bottle/prefix layout, .zip/.dmg/.pkg(XAR+cpio/gzip/pbzx)/.app installer, Bottles/Lutris runner generator
└── macrun/         # CLI: `run`, `inspect`, `install`, `prefix`, `integrate`, `lutris-yaml`, `doctor`
lutris/
└── blackmagic-atem-switchers.yml  # Ready-to-import Lutris installer script
```

## Key Architecture Highlights

- **Wine-Style macOS Prefix VFS**: Every prefix isolates its own `<prefix>/macos` root mapping `/Library`, `/Applications`, `/System`, `/Users`, `/Volumes`, `/private/tmp`, `/private/var`, and `/usr/lib/*.dylib` alongside virtualized guest `HOME`/`TMPDIR` and prefix-scoped POSIX IPC (`sem_open`/`shm_open`).
- **Independent macOS Versions (Virtual Environments)**: `macrun version create` builds versioned macOS runtime roots (`macos-11.7` Big Sur, `macos-12.7` Monterey, `macos-13.6` Ventura, `macos-14.6` Sonoma, `macos-15.2` Sequoia, or custom versions) containing their own linked abstract `/System/Library/Frameworks`, `SystemVersion.plist`, `/usr/lib/*.dylib`, and pinned `macrun-bin` runtime; prefixes link to any version and report matching `sysctl`/`uname`/`SystemVersion.plist`/`NSProcessInfo`/`@available` identities.
- **Native C++ Exception Unwinding**: Translates Apple compact unwind tables (`__TEXT,__unwind_info`) into DWARF `.eh_frame` registered via `libgcc_s.so.1` so Mach-O binaries throw and catch C++ exceptions natively.
- **X11 / XWayland AppKit Bridge**: `CALayer` / `IOSurface` backing stores blit BGRA frames directly via `XPutImage`, while X11 pointer, scroll, keyboard, expose, resize, and `WM_DELETE_WINDOW` events translate into Cocoa `NSEvent`s dispatched to AppKit/`QNSView` handlers.
- **Verified Apps**: Tested with **Blackmagic ATEM Software Control** (Universal Qt 6.6.0 GUI app + 14 bundled frameworks + 6 runtime Qt plugins + `BMDSwitcherAPI.bundle`), which boots and renders live UI windows (`QDialogClassWindow`, `SwitcherWindowClassWindow`, `LanguageDialogClassWindow`) directly to X11/XWayland with zero crashes.

## Independent macOS Versions & Bottles/Lutris Integration

Create isolated macOS version environments, link prefixes to different versions, or expose every version as its own selectable runner in Bottles and Lutris:

```bash
# List built-in macOS presets (Big Sur, Monterey, Ventura, Sonoma, Sequoia)
./target/release/macrun version presets

# Create independent macOS version environments with linked abstract libraries
./target/release/macrun version create ventura --integrate
./target/release/macrun version create sequoia --integrate

# Or install default + all created versions into Bottles & Lutris at once
cargo build --release -p macrun
./target/release/macrun integrate --all-versions
```

- **Bottles**: Create a new **Custom** bottle, choose **`macrun-0.1`** (or a specific **`macrun-macos-13.6`** / **`macrun-macos-15.2`** runner), and click **Run Executable** on any macOS `.zip`, `.dmg`, `.pkg`, or `.app`. Installed `.app` bundles automatically get `.macrun.exe` launcher shortcuts inside `drive_c/macrun-apps/`.
- **Lutris**: Import [lutris/blackmagic-atem-switchers.yml](lutris/blackmagic-atem-switchers.yml) or add a Wine game using version **`macrun-0.1`** (or **`macrun-<version-id>`**).

## CLI Usage

```bash
# Check Linux SUD support, host bridges (libz / libc++), installed versions, and runners
macrun doctor

# Initialize, inspect, or switch macOS version of a prefix
macrun prefix init --prefix ~/mac-bottles/atem --macos ventura
macrun prefix set-version --prefix ~/mac-bottles/atem sequoia
macrun prefix info --prefix ~/mac-bottles/atem
macrun prefix list --prefix ~/mac-bottles/atem

# Install a macOS .zip / .dmg / .pkg / .app directly into a prefix
macrun install --prefix ~/mac-bottles/atem /path/to/Blackmagic_ATEM_Switchers_Macintosh_11.0.1.zip

# Deep transitive Mach-O audit (resolves bundled @rpath dylibs & groups missing framework symbols)
macrun inspect --prefix ~/mac-bottles/atem "C:\macrun-apps\ATEM Software Control.macrun.exe"

# Run a Mach-O binary, .app bundle, or .macrun.exe shortcut
macrun run --prefix ~/mac-bottles/atem --verbose "C:\macrun-apps\ATEM Software Control.macrun.exe"
```

## License

This project is licensed under the [Mozilla Public License 2.0 (MPL-2.0)](LICENSE.txt).
