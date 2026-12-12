//! Bottom-up macOS compatibility dependency inventory:
//! **Linux Host -> Tier 0 (Kernel/ABI) -> Tier 1 (Core) -> Tier 2 (Foundation/Swift)
//! -> Tier 3 (AppKit/QuartzCore) -> Tier 4 (Media/GPU/Web)**.
//!
//! Tracks live Linux host capabilities (`pkg-config` libraries, CLI tools, native file dialogs),
//! installed open-source prefix Mach-O libraries (e.g. `swift-6.1` from `swift.org`),
//! and optional macOS installer ISO inspection (e.g. `macOS-Golden-Gate-27.0.iso`).

use std::path::Path;
use std::process::Command;

use crate::libraries::list_installed_macho_dylibs;
use crate::prefix::PrefixLayout;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    LinuxHost,
    Tier0Abi,
    Tier1Core,
    Tier2FoundationSwift,
    Tier3AppKitQuartz,
    Tier4MediaGpuWeb,
}

impl Tier {
    pub fn label(self) -> &'static str {
        match self {
            Tier::LinuxHost => "Linux Host",
            Tier::Tier0Abi => "Tier 0: Kernel / POSIX / ObjC / Security",
            Tier::Tier1Core => "Tier 1: CoreFoundation / CoreGraphics / CoreText / ImageIO",
            Tier::Tier2FoundationSwift => "Tier 2: Foundation & Swift Runtime",
            Tier::Tier3AppKitQuartz => "Tier 3: AppKit & QuartzCore",
            Tier::Tier4MediaGpuWeb => "Tier 4: Media, Audio, MIDI, GPU & Web",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SupportState {
    Ready,
    Partial,
    Missing,
}

impl SupportState {
    pub fn as_str(self) -> &'static str {
        match self {
            SupportState::Ready => "READY",
            SupportState::Partial => "PARTIAL",
            SupportState::Missing => "MISSING",
        }
    }
}

#[derive(Debug, Clone)]
pub struct TierItemStatus {
    pub tier: Tier,
    pub darwin_lib: &'static str,
    pub provider: &'static str,
    pub open_source_ref: &'static str,
    pub state: SupportState,
    pub detail: String,
}

#[derive(Debug, Clone)]
pub struct IsoInspection {
    pub path: String,
    pub size_bytes: u64,
    pub has_shared_support_dmg: bool,
    pub installer_app: Option<String>,
}

fn pkg_config_version(pkg: &str) -> Option<String> {
    let out = Command::new("pkg-config")
        .args(["--modversion", pkg])
        .output()
        .ok()?;
    if out.status.success() {
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !s.is_empty() {
            return Some(s);
        }
    }
    None
}

fn which_tool(name: &str) -> bool {
    Command::new("which")
        .arg(name)
        .output()
        .is_ok_and(|o| o.status.success())
}

fn python_has_module(mod_name: &str) -> bool {
    Command::new("python3")
        .args(["-c", &format!("import {mod_name}")])
        .output()
        .is_ok_and(|o| o.status.success())
}

/// Inspect a macOS installer ISO (such as `macOS-Golden-Gate-27.0.iso`) using `7z`
/// without extracting its multi-gigabyte payload.
pub fn inspect_macos_iso(iso_path: &Path) -> Option<IsoInspection> {
    let meta = std::fs::metadata(iso_path).ok()?;
    let out = Command::new("7z").args(["l"]).arg(iso_path).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let has_shared_support_dmg = text.contains("SharedSupport.dmg");
    let installer_app = text
        .lines()
        .find_map(|line| {
            let idx = line.find("Install macOS ")?;
            let rest = &line[idx..];
            let end = rest.find(".app")?;
            Some(rest[..end + 4].to_string())
        });
    Some(IsoInspection {
        path: iso_path.display().to_string(),
        size_bytes: meta.len(),
        has_shared_support_dmg,
        installer_app,
    })
}

/// Probe Linux Host + Tier 0..4 library status for a given prefix.
pub fn audit_tiers(prefix: Option<&PrefixLayout>) -> Vec<TierItemStatus> {
    let installed_macho: Vec<String> = prefix
        .map(|p| {
            list_installed_macho_dylibs(p)
                .into_iter()
                .filter_map(|pb| pb.file_name().and_then(|s| s.to_str()).map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let has_macho = |name: &str| installed_macho.iter().any(|n| n == name);

    let wayland = pkg_config_version("wayland-client");
    let x11 = pkg_config_version("x11");
    let vulkan = pkg_config_version("vulkan");
    let freetype = pkg_config_version("freetype2");
    let fontconfig = pkg_config_version("fontconfig");
    let icu = pkg_config_version("icu-uc");
    let pipewire = pkg_config_version("libpipewire-0.3");
    let alsa = pkg_config_version("alsa");
    let avcodec = pkg_config_version("libavcodec");
    let openssl = pkg_config_version("openssl");
    let curl = pkg_config_version("libcurl");
    let sqlite = pkg_config_version("sqlite3");
    let zlib = pkg_config_version("zlib");
    let libxml2 = pkg_config_version("libxml-2.0");
    let libpng = pkg_config_version("libpng16").or_else(|| pkg_config_version("libpng"));
    let webkit = pkg_config_version("webkit2gtk-4.1");
    let has_dialog = which_tool("zenity")
        || which_tool("kdialog")
        || python_has_module("tkinter")
        || python_has_module("gi");
    let has_7z = which_tool("7z");

    let mut items = Vec::new();

    // --- Linux Host ---
    items.push(TierItemStatus {
        tier: Tier::LinuxHost,
        darwin_lib: "Display (Wayland / X11)",
        provider: "wayland-client + x11",
        open_source_ref: "freedesktop Wayland / Xorg",
        state: if wayland.is_some() || x11.is_some() { SupportState::Ready } else { SupportState::Missing },
        detail: format!("wayland={}, x11={}", wayland.as_deref().unwrap_or("none"), x11.as_deref().unwrap_or("none")),
    });
    items.push(TierItemStatus {
        tier: Tier::LinuxHost,
        darwin_lib: "GPU (Vulkan)",
        provider: "vulkan",
        open_source_ref: "Khronos Vulkan Loader",
        state: if vulkan.is_some() { SupportState::Ready } else { SupportState::Missing },
        detail: vulkan.clone().unwrap_or_else(|| "not installed".into()),
    });
    items.push(TierItemStatus {
        tier: Tier::LinuxHost,
        darwin_lib: "Fonts & Unicode",
        provider: "freetype2 + fontconfig + icu-uc",
        open_source_ref: "FreeType / Fontconfig / ICU",
        state: if freetype.is_some() && fontconfig.is_some() { SupportState::Ready } else { SupportState::Partial },
        detail: format!(
            "freetype={}, fontconfig={}, icu={}",
            freetype.as_deref().unwrap_or("none"),
            fontconfig.as_deref().unwrap_or("none"),
            icu.as_deref().unwrap_or("none")
        ),
    });
    items.push(TierItemStatus {
        tier: Tier::LinuxHost,
        darwin_lib: "Audio & MIDI",
        provider: "libpipewire-0.3 + alsa",
        open_source_ref: "PipeWire / ALSA",
        state: if pipewire.is_some() && alsa.is_some() { SupportState::Ready } else { SupportState::Partial },
        detail: format!("pipewire={}, alsa={}", pipewire.as_deref().unwrap_or("none"), alsa.as_deref().unwrap_or("none")),
    });
    items.push(TierItemStatus {
        tier: Tier::LinuxHost,
        darwin_lib: "Video Decode/Encode",
        provider: "libavcodec + libavformat + libswscale",
        open_source_ref: "FFmpeg",
        state: if avcodec.is_some() { SupportState::Ready } else { SupportState::Missing },
        detail: avcodec.clone().unwrap_or_else(|| "not installed".into()),
    });
    items.push(TierItemStatus {
        tier: Tier::LinuxHost,
        darwin_lib: "Crypto / HTTP / SQLite",
        provider: "openssl + libcurl + sqlite3",
        open_source_ref: "OpenSSL / cURL / SQLite",
        state: if openssl.is_some() && curl.is_some() && sqlite.is_some() { SupportState::Ready } else { SupportState::Partial },
        detail: format!(
            "openssl={}, curl={}, sqlite={}",
            openssl.as_deref().unwrap_or("none"),
            curl.as_deref().unwrap_or("none"),
            sqlite.as_deref().unwrap_or("none")
        ),
    });
    items.push(TierItemStatus {
        tier: Tier::LinuxHost,
        darwin_lib: "Native File Dialogs & ISO Tools",
        provider: "zenity / kdialog / python3-tk / gtk + 7z",
        open_source_ref: "xdg-desktop-portal / GTK / Tk / 7-Zip",
        state: if has_dialog && has_7z { SupportState::Ready } else { SupportState::Partial },
        detail: format!("file_dialog={}, 7z={}", has_dialog, has_7z),
    });

    // --- Tier 0: Kernel / POSIX / ObjC / Dispatch / Security ---
    items.push(TierItemStatus {
        tier: Tier::Tier0Abi,
        darwin_lib: "libSystem.B.dylib",
        provider: "darwin-libs (POSIX/Mach/kqueue/pthreads)",
        open_source_ref: "Apple Libc / libpthread / xnu",
        state: SupportState::Ready,
        detail: "Host syscall & Mach IPC ABI bridge".into(),
    });
    items.push(TierItemStatus {
        tier: Tier::Tier0Abi,
        darwin_lib: "libobjc.A.dylib",
        provider: "darwin-libs/objc (ObjC2 + ivar sliding)",
        open_source_ref: "Apple objc4 / gnustep-libobjc2",
        state: SupportState::Ready,
        detail: "Non-fragile ivars, msgSend/Super2/stret, KVO".into(),
    });
    items.push(TierItemStatus {
        tier: Tier::Tier0Abi,
        darwin_lib: "libc++.1.dylib",
        provider: "darwin-libs/libcxx_sync",
        open_source_ref: "LLVM libcxx / libcxxabi",
        state: SupportState::Ready,
        detail: "C++17/20 sync & ABI thunks".into(),
    });
    items.push(TierItemStatus {
        tier: Tier::Tier0Abi,
        darwin_lib: "libdispatch.dylib",
        provider: "darwin-libs/dispatch",
        open_source_ref: "swift-corelibs-libdispatch",
        state: SupportState::Ready,
        detail: "Queues, groups, semaphores, sources, queue-specific".into(),
    });
    items.push(TierItemStatus {
        tier: Tier::Tier0Abi,
        darwin_lib: "libsqlite3 / libz / libxml2 / libbz2 / libiconv / libbsm",
        provider: "darwin-libs/host_bridges (direct Linux C-ABI forward)",
        open_source_ref: "SQLite / zlib / libxml2 / bzip2 / glibc iconv",
        state: if sqlite.is_some() && zlib.is_some() && libxml2.is_some() {
            SupportState::Ready
        } else {
            SupportState::Partial
        },
        detail: format!(
            "sqlite3={}, zlib={}, libxml2={}, libbz2+iconv+audit_token_to_pid",
            sqlite.as_deref().unwrap_or("none"),
            zlib.as_deref().unwrap_or("none"),
            libxml2.as_deref().unwrap_or("none")
        ),
    });
    items.push(TierItemStatus {
        tier: Tier::Tier0Abi,
        darwin_lib: "Security.framework / CFNetwork / Network.framework",
        provider: "darwin-libs/host_bridges (OpenSSL + libcurl + nw_*)",
        open_source_ref: "OpenSSL / cURL",
        state: if openssl.is_some() && curl.is_some() { SupportState::Ready } else { SupportState::Partial },
        detail: format!(
            "OpenSSL={} (SHA/AES-CBC/GCM/ChaCha20-Poly1305/SecRandom), libcurl={} (NSURLSession), Keychain, nw_path_monitor/nw_connection",
            openssl.as_deref().unwrap_or("none"),
            curl.as_deref().unwrap_or("none")
        ),
    });

    // --- Tier 1: CoreFoundation / CoreGraphics / CoreText / ImageIO ---
    items.push(TierItemStatus {
        tier: Tier::Tier1Core,
        darwin_lib: "CoreFoundation.framework",
        provider: "darwin-libs/cf",
        open_source_ref: "swift-corelibs-foundation (CF)",
        state: SupportState::Ready,
        detail: "CFRunLoop, CFSocket, CFPreferences, collections, plists".into(),
    });
    items.push(TierItemStatus {
        tier: Tier::Tier1Core,
        darwin_lib: "CoreGraphics.framework",
        provider: "darwin-gui/coregraphics",
        open_source_ref: "Cairo / tiny-skia",
        state: SupportState::Ready,
        detail: "Bitmap contexts, CTM, paths, gradients, CGImage blitting".into(),
    });
    items.push(TierItemStatus {
        tier: Tier::Tier1Core,
        darwin_lib: "CoreText.framework",
        provider: "darwin-gui/coretext (FreeType + Fontconfig)",
        open_source_ref: "FreeType / Fontconfig / HarfBuzz",
        state: if freetype.is_some() && fontconfig.is_some() { SupportState::Ready } else { SupportState::Partial },
        detail: "Glyph rasterization, CTLine, word-wrapped rendering".into(),
    });
    items.push(TierItemStatus {
        tier: Tier::Tier1Core,
        darwin_lib: "ImageIO.framework / IOSurface.framework",
        provider: "darwin-libs/host_bridges + darwin-gui (libpng16 + ICNS)",
        open_source_ref: "libpng / libjpeg / IOSurface",
        state: if libpng.is_some() { SupportState::Ready } else { SupportState::Partial },
        detail: format!(
            "CGImageSource* (libpng16={} + ICNS -> CGImageRef) & IOSurface backing",
            libpng.as_deref().unwrap_or("none")
        ),
    });

    // --- Tier 2: Foundation & Swift ---
    let swift_ready = has_macho("libswiftCore.dylib");
    items.push(TierItemStatus {
        tier: Tier::Tier2FoundationSwift,
        darwin_lib: "libswiftCore.dylib (+ Swift stdlib)",
        provider: "Real Mach-O via Library Manager (swift.org)",
        open_source_ref: "swiftlang/swift (Apache 2.0)",
        state: if swift_ready { SupportState::Ready } else { SupportState::Missing },
        detail: if swift_ready {
            format!("{} real Swift Mach-O dylibs installed in prefix", installed_macho.len())
        } else {
            "Run `macrun libs install swift-6.1`".into()
        },
    });
    items.push(TierItemStatus {
        tier: Tier::Tier2FoundationSwift,
        darwin_lib: "Foundation.framework / libswiftFoundation",
        provider: "darwin-libs/objc (KVO, KVC, UndoManager, Archiver, Predicates)",
        open_source_ref: "swiftlang/swift-foundation / GNUstep Base",
        state: SupportState::Ready,
        detail: "Collections, NSKeyedArchiver, KVO/KVC, NSPredicate, NSUndoManager, Formatters, NSURLSession".into(),
    });
    items.push(TierItemStatus {
        tier: Tier::Tier2FoundationSwift,
        darwin_lib: "CryptoKit.framework",
        provider: "darwin-libs/host_bridges (OpenSSL EVP AEAD + SHA)",
        open_source_ref: "apple/swift-crypto + OpenSSL",
        state: if openssl.is_some() { SupportState::Ready } else { SupportState::Partial },
        detail: format!(
            "ChaCha20-Poly1305, AES-256-GCM, SHA-1/256/512 via OpenSSL={}",
            openssl.as_deref().unwrap_or("none")
        ),
    });

    // --- Tier 3: AppKit & QuartzCore ---
    items.push(TierItemStatus {
        tier: Tier::Tier3AppKitQuartz,
        darwin_lib: "AppKit.framework / Cocoa.framework",
        provider: "darwin-libs/objc + darwin-gui (Wayland/X11)",
        open_source_ref: "GNUstep GUI / Cocotron",
        state: if wayland.is_some() || x11.is_some() { SupportState::Ready } else { SupportState::Partial },
        detail: "Interactive controls, NSTableView, NSTabView, text edit, NSOpenPanel/NSSavePanel, NSLayoutConstraint solver".into(),
    });
    items.push(TierItemStatus {
        tier: Tier::Tier3AppKitQuartz,
        darwin_lib: "QuartzCore.framework",
        provider: "darwin-libs/objc + darwin-gui compositor",
        open_source_ref: "Vulkan / Wayland compositor",
        state: SupportState::Ready,
        detail: "CALayer tree (bg/border/radius/opacity/sublayers) & CATransaction hooks".into(),
    });

    // --- Tier 4: Media, Audio, MIDI, GPU & Web ---
    items.push(TierItemStatus {
        tier: Tier::Tier4MediaGpuWeb,
        darwin_lib: "CoreAudio / AudioToolbox / AudioUnit / CoreMIDI",
        provider: "darwin-libs/audio + host PipeWire/ALSA",
        open_source_ref: "PipeWire / ALSA",
        state: if pipewire.is_some() && alsa.is_some() { SupportState::Ready } else { SupportState::Partial },
        detail: format!(
            "CAClock/AudioUnit/MIDI shims + host PipeWire={}, ALSA={}",
            pipewire.as_deref().unwrap_or("none"),
            alsa.as_deref().unwrap_or("none")
        ),
    });
    items.push(TierItemStatus {
        tier: Tier::Tier4MediaGpuWeb,
        darwin_lib: "AVFoundation / VideoToolbox / CoreMedia / CoreVideo",
        provider: "darwin-libs/media + host FFmpeg",
        open_source_ref: "FFmpeg",
        state: if avcodec.is_some() { SupportState::Ready } else { SupportState::Partial },
        detail: format!(
            "CMTime/CVPixelBuffer/VT shims + AVURLAsset FFmpeg probe (libavcodec={})",
            avcodec.as_deref().unwrap_or("none")
        ),
    });
    items.push(TierItemStatus {
        tier: Tier::Tier4MediaGpuWeb,
        darwin_lib: "Metal / MetalKit / CoreImage / GLKit",
        provider: "darwin-libs/host_bridges (Vulkan GPU probe) + CG raster",
        open_source_ref: "Vulkan / Mesa",
        state: if vulkan.is_some() { SupportState::Ready } else { SupportState::Partial },
        detail: format!("Live Vulkan={} GPU enumeration + raster fallback", vulkan.as_deref().unwrap_or("none")),
    });
    items.push(TierItemStatus {
        tier: Tier::Tier4MediaGpuWeb,
        darwin_lib: "Accelerate.framework",
        provider: "darwin-libs/vdsp + host_bridges (IEEE-754 BLAS/LAPACK)",
        open_source_ref: "vDSP / BLAS / LAPACK",
        state: SupportState::Ready,
        detail: "Pure-Rust cblas_dgemm, dgesv_, FFT, biquad, conv, vDSP".into(),
    });
    items.push(TierItemStatus {
        tier: Tier::Tier4MediaGpuWeb,
        darwin_lib: "WebKit / OpenGL / Carbon / Modern macOS Frameworks",
        provider: "darwin-libs/objc_extra + darwin-gui/opengl + host WebKitGTK",
        open_source_ref: "WebKitGTK 4.1 / Mesa OpenGL",
        state: if webkit.is_some() { SupportState::Ready } else { SupportState::Partial },
        detail: format!(
            "WKWebView (webkit2gtk-4.1={}), CGL/OpenGL, Carbon/TIS, LocalAuthentication, UserNotifications, CoreWLAN, PDFKit, StoreKit, ScreenCaptureKit, Vision/CoreML",
            webkit.as_deref().unwrap_or("none")
        ),
    });

    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audit_tiers_covers_linux_host_through_tier4() {
        let items = audit_tiers(None);
        assert!(items.iter().any(|i| i.tier == Tier::LinuxHost));
        assert!(items.iter().any(|i| i.tier == Tier::Tier0Abi));
        assert!(items.iter().any(|i| i.tier == Tier::Tier1Core));
        assert!(items.iter().any(|i| i.tier == Tier::Tier2FoundationSwift));
        assert!(items.iter().any(|i| i.tier == Tier::Tier3AppKitQuartz));
        assert!(items.iter().any(|i| i.tier == Tier::Tier4MediaGpuWeb));
    }
}
