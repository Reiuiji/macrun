//! macOS GUI translation layer (CoreGraphics, CoreText, IOSurface, Pasteboard, CoreVideo, IOKit, X11 backend).

pub mod audio_hw;
pub mod coregraphics;
pub mod coretext;
pub mod opengl;
pub mod pasteboard;
pub mod x11_backend;

use std::collections::HashMap;

pub fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    coregraphics::register_symbols(s);
    coretext::register_symbols(s);
    opengl::register_symbols(s);
    pasteboard::register_symbols(s);
    audio_hw::register_symbols(s);
}
