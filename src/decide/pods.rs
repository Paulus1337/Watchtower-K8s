use crate::kube::Pod;
use crate::reference;
use std::collections::{BTreeMap, BTreeSet};

const UNFINISHED: usize = 3;

pub(super) type Ids = BTreeMap<String, String>;

pub(super) fn images<'a>(pods: &'a [Pod], container: &'a str) -> impl Iterator<Item = Option<(String, String)>> + 'a {
    let started = move |pod: &'a Pod| pod.images.iter().find(|(name, id)| name == container && !id.is_empty());
    pods.iter().filter_map(started).map(|(_, id)| reference::image_id(id))
}

pub(super) fn running(pods: &[Pod], container: &str, repository: &str, ids: &Ids) -> Vec<Option<String>> {
    let digest = |(name, digest): (String, String)| {
        if name == repository { Some(digest) } else { ids.get(&digest).cloned() }
    };
    images(pods, container).map(|image| image.and_then(digest)).collect()
}

pub(super) fn own(pods: &[Pod], container: &str, repository: &str) -> BTreeSet<String> {
    images(pods, container).flatten().filter(|(name, _)| name == repository).map(|(_, digest)| digest).collect()
}

pub(super) fn shown(pods: &[Pod], container: &str, repository: &str) -> Option<BTreeSet<String>> {
    let scheduled = pods.iter().filter(|pod| !pod.unscheduled).count();
    let own = |image: Option<(String, String)>| image.filter(|(name, _)| name == repository).map(|(_, digest)| digest);
    let found: Vec<String> = images(pods, container).map(own).collect::<Option<_>>()?;
    (scheduled > 0 && found.len() == scheduled).then(|| found.into_iter().collect())
}

pub(super) fn loaded(pods: &[Pod], container: &str) -> Vec<String> {
    images(pods, container).flatten().filter(|(name, _)| name.is_empty()).map(|(_, id)| id).collect()
}

pub(super) fn foreign(pods: &[Pod], container: &str, repository: &str) -> Vec<String> {
    let named = images(pods, container).flatten();
    named.filter(|(name, _)| !name.is_empty() && name != repository).map(|(_, digest)| digest).collect()
}

pub(super) fn idle(pods: &[Pod], container: &str) -> bool {
    images(pods, container).next().is_none()
}

pub(super) fn placed(pods: &[Pod], container: &str) -> bool {
    pods.iter().any(|pod| pod.images.iter().any(|(name, _)| name == container))
}

pub(super) fn waits(pods: &[Pod], container: &str) -> bool {
    pods.iter().any(|pod| pod.images.iter().any(|(name, id)| name == container && id.is_empty()))
}

pub(super) fn asked(pod: &Pod, pull: &str) -> Option<bool> {
    pod.pulls.iter().find(|(name, _)| name == pull).map(|(_, done)| *done)
}

pub(super) fn free(pod: &Pod) -> usize {
    UNFINISHED.saturating_sub(pod.pulls.iter().filter(|(_, done)| !done).count())
}

pub(super) fn tried(pod: &Pod, pull: &str) -> bool {
    asked(pod, pull).is_some() || free(pod) == 0
}

pub(super) fn full(pod: &Pod, pull: &str) -> bool {
    asked(pod, pull).is_none() && free(pod) == 0
}
