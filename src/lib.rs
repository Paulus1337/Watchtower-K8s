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
pub(crate) const SETTINGS: [&str; 4] = [ENABLE, MONITOR_ONLY, CONTAINERS, COOLDOWN];
pub const STATE: &str = "watchtower-k8s/state";
pub const RESTARTED_AT: &str = "watchtower-k8s/restartedAt";
pub const IMAGES: &str = "watchtower-k8s/images";
pub(crate) const PULL: &str = "watchtower-pull-";
