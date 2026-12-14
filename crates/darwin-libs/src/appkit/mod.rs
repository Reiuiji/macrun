//! AppKit UI support modules: `.nib` archive loader, `.car` asset catalog decoder,
//! Auto Layout / spring-and-strut solver, X11 menubar model/renderer, and SDK shims.

pub mod car;
pub mod ext;
pub mod layout;
pub(crate) mod menubar;
pub mod nib;
