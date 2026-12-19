//! macOS prefix ("bottle") manager, `.zip`/`.dmg`/`.pkg`/`.app` installer, and Lutris/Bottles runner integration.

pub mod installer;
pub mod libraries;
pub mod prefix;
pub mod runners;
pub mod tiers;
pub mod versions;

pub use installer::{InstallOptions, InstallReport, install_package, install_runtime_libs};
pub use libraries::{
    LibraryEntry, LibraryStatus, default_libraries_dir, find_library, install_library_into_prefix,
    library_catalog, list_catalog_library_files, list_installed_macho_dylibs,
    list_prefix_libraries, remove_library_from_prefix,
};
pub use prefix::{
    DisplayBackendMode, InstalledApp, PrefixLayout, PrefixSummary, create_native_prefix,
    default_prefixes_dir, delete_prefix, ensure_compat_fonts, inspect_prefix, list_prefixes,
    rewrite_ttf_family_name,
};
pub use runners::{
    RUNNER_NAME, RunnerInstallResult, detect_runner_parents, detect_runner_targets,
    generate_lutris_installer_yaml, install_runner_at, install_versioned_runner_at,
};
pub use versions::{
    ABSTRACT_FRAMEWORKS, ABSTRACT_USR_LIBS, MacOsVersionEnv, default_versions_dir,
    populate_abstract_rootfs,
};
