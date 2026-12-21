//! macOS GUI translation layer (CoreGraphics, CoreText, IOSurface, Pasteboard, CoreVideo, IOKit, CoreMIDI, Wayland & X11 backends).

pub mod audio_hw;
pub mod coregraphics;
pub mod coremidi;
pub mod coretext;
pub mod iokit;
pub mod opengl;
pub mod pasteboard;
pub mod wayland_backend;
pub mod webkit;
pub mod x11_backend;

use std::collections::HashMap;

pub fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    coregraphics::register_symbols(s);
    coretext::register_symbols(s);
    opengl::register_symbols(s);
    pasteboard::register_symbols(s);
    iokit::register_symbols(s);
    coremidi::register_symbols(s);
    audio_hw::register_symbols(s);
}
