#![forbid(unsafe_code)]
#![deny(clippy::dbg_macro, clippy::expect_used, clippy::indexing_slicing, clippy::panic, clippy::string_slice)]
#![deny(clippy::unwrap_used)]

pub mod app;
pub mod clock;
pub mod config;
pub mod decide;
pub mod guard;
pub mod http;
pub mod json;
pub mod keyring;
pub mod kube;
pub mod reference;
pub mod registry;
pub mod report;
pub mod rollout;
pub mod server;
pub mod state;

pub(crate) const NAME: &str = "watchtower-k8s";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const ENABLE: &str = "watchtower-k8s/enable";
pub const MONITOR_ONLY: &str = "watchtower-k8s/monitor-only";
pub const CONTAINERS: &str = "watchtower-k8s/containers";
pub const COOLDOWN: &str = "watchtower-k8s/cooldown";
pub const GROUP: &str = "watchtower-k8s/group";
pub const GROUP_WITNESS: &str = "watchtower-k8s/group-witness";
pub const GROUP_ROLLBACK: &str = "watchtower-k8s/group-rollback";
pub(crate) const SETTINGS: [&str; 7] =
    [ENABLE, MONITOR_ONLY, CONTAINERS, COOLDOWN, GROUP, GROUP_WITNESS, GROUP_ROLLBACK];
pub const STATE: &str = "watchtower-k8s/state";
pub const RESTARTED_AT: &str = "watchtower-k8s/restartedAt";
pub const IMAGES: &str = "watchtower-k8s/images";
pub(crate) const PULL: &str = "watchtower-pull-";
