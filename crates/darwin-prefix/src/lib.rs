//! macOS prefix ("bottle") manager, `.zip`/`.dmg`/`.pkg`/`.app` installer, and Lutris/Bottles runner integration.

pub mod installer;
pub mod prefix;
pub mod runners;
pub mod versions;

pub use installer::{InstallOptions, InstallReport, install_package};
pub use prefix::{
    InstalledApp, PrefixLayout, PrefixSummary, create_native_prefix, default_prefixes_dir,
    delete_prefix, inspect_prefix, list_prefixes,
};
pub use runners::{
    RUNNER_NAME, RunnerInstallResult, detect_runner_parents, detect_runner_targets,
    generate_lutris_installer_yaml, install_runner_at, install_versioned_runner_at,
};
pub use versions::{
    ABSTRACT_FRAMEWORKS, ABSTRACT_USR_LIBS, MacOsVersionEnv, default_versions_dir,
    populate_abstract_rootfs,
};
