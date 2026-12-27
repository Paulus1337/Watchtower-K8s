use std::collections::BTreeSet;

use crate::rollout::{ON_DELETE, PARTITIONED, PAUSED, SCALED_TO_ZERO, TERMINATING};

pub(super) const RETRY: &str = "Retry";
pub(super) const REPAIR: &str = "Repair";
pub(super) const COOLING: &str = "Cooldown";
pub(super) const ROLLOUT_LIMIT: &str = "RolloutLimit";
pub(super) const RECALLED: &str = "Recalled";
pub(super) const SUPERSEDED: &str = "Superseded";
pub(super) const PULL_POLICY: &str = "PullPolicy";
pub(super) const PINNED: &str = "DigestPinned";
pub(super) const INVALID_IMAGE: &str = "InvalidImage";
pub(super) const SHORT_NAME: &str = "ShortName";
pub(super) const NO_PLATFORM: &str = "NoPlatform";
pub(super) const OWNED: &str = "Owned";
pub(super) const NOT_SETTLED: &str = "NotSettled";
pub(super) const NOT_RUNNING: &str = "NotRunning";
pub(super) const NAMESPACE_HALTED: &str = "NamespaceHalted";
pub(super) const PULL_NEEDED: &str = "PullNeeded";
pub(super) const NODE_TAG: &str = "NodeTag";
pub(super) const ROLLED_BACK: &str = "RolledBack";
pub(super) const INVALID_CONFIG: &str = "InvalidConfig";
pub(super) const STATE_INVALID: &str = "StateInvalid";
pub(super) const STATE_VERSION: &str = "StateVersion";
pub(super) const STATE_LOST: &str = "StateLost";
pub const PULL_SECRET_FORBIDDEN: &str = "PullSecretForbidden";
pub(super) const STUCK: &str = "CheckFailed";
pub(super) const IMAGE_ID_UNKNOWN: &str = "ImageIDUnknown";
pub(super) const ALREADY_CURRENT: &str = "AlreadyCurrent";
pub const GROUP_INVALID: &str = "GroupInvalid";
pub(super) const GROUP_WAITS: &str = "GroupWaits";
pub(super) const NO_WAY_BACK: &str = "NoWayBack";
pub(super) const PIN_LOST: &str = "PinLost";
const NAMED: usize = 5;
pub const REMEDIES: [(&str, &str); 29] = [
    (PULL_POLICY, "with imagePullPolicy Never the node never asks for a new image, change it or use monitor-only"),
    (PINNED, "the image is pinned by digest, remove the digest to follow the tag again"),
    (INVALID_IMAGE, "the image name cannot be read"),
    (
        SHORT_NAME,
        "it is not certain that this short name comes from Docker Hub, write the image with its registry host",
    ),
    (NO_PLATFORM, "the new image has no manifest for the platforms of this cluster"),
    (PAUSED, "resume the Deployment"),
    (ON_DELETE, "use the RollingUpdate update strategy"),
    (PARTITIONED, "set the partition to 0"),
    (SCALED_TO_ZERO, "scale the workload up"),
    (OWNED, "the workload is managed by another controller, annotate its owner"),
    (TERMINATING, "the workload is being deleted"),
    (NOT_SETTLED, "a rollout that this controller did not start has to finish first"),
    (NOT_RUNNING, "no pod has started yet, the node may be away or the image cannot be pulled"),
    (NAMESPACE_HALTED, "an update in this namespace failed, repair it or wait a day"),
    (
        PULL_NEEDED,
        "with imagePullPolicy IfNotPresent the node has to pull the tag before the restart, which needs --pull-first, \
         patch on pods/ephemeralcontainers and nodes with containerd: allow it, or use imagePullPolicy Always",
    ),
    (
        NODE_TAG,
        "the nodes get another image for this tag than the registry that was asked, it is tried again once a night \
         and after a week once a week: look at the registry mirror of the nodes, or use imagePullPolicy Always",
    ),
    (ROLLED_BACK, "an earlier version was put back, it stays until the next new image"),
    (INVALID_CONFIG, "the name or the value of the annotation is not valid, correct it"),
    (STATE_INVALID, "the state annotation could not be read and is built again"),
    (STATE_VERSION, "the state annotation was written by a newer version, upgrade this controller"),
    (STATE_LOST, "the state annotation was removed after a roll, the image of the tag is taken as current"),
    (PULL_SECRET_FORBIDDEN, "allow get on the image pull secrets of this namespace"),
    (STUCK, "the registry could not be asked, the state is kept and the check is repeated"),
    (IMAGE_ID_UNKNOWN, "a pod reports no usable image digest, the tag digest is taken as running"),
    (ALREADY_CURRENT, "the pods already run the new image, nothing is rolled"),
    (
        GROUP_INVALID,
        "the annotations of the group are not the same on every member or name a workload that cannot be one, \
         correct them: nothing of the group is updated until then",
    ),
    (GROUP_WAITS, "the group is updated as one release once every member and witness is available and free"),
    (
        NO_WAY_BACK,
        "not every pod reports a registry digest of the image it runs, so the group could not be taken back and \
         is not updated",
    ),
    (
        PIN_LOST,
        "the digest that kept the group on the images of before was removed, the pods start the release that was \
         taken back",
    ),
];

pub(super) fn base(code: &str) -> &str {
    code.split_once(':').map_or(code, |(base, _)| base)
}

pub(super) fn some<'a>(names: impl ExactSizeIterator<Item = &'a String>) -> String {
    let more = names.len().saturating_sub(NAMED);
    let named = names.take(NAMED).map(String::as_str).collect::<Vec<_>>().join(", ");
    if more == 0 { named } else { format!("{named} and {more} more") }
}

pub(super) fn describe(codes: &[(&String, &BTreeSet<String>)]) -> String {
    let one = |(code, details): &(&String, &BTreeSet<String>)| {
        let known = REMEDIES.iter().find(|(name, _)| *name == base(code));
        let remedy = known.map_or("see the documentation", |(_, remedy)| remedy);
        let subject = if details.is_empty() { String::new() } else { format!(" [{}]", some(details.iter())) };
        format!("{code}{subject}: {remedy}")
    };
    codes.iter().map(one).collect::<Vec<_>>().join("; ")
}
