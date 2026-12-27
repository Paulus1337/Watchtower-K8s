use super::{Part, Step, release};
use crate::decide::pods::{asked, free};
use crate::decide::stage::{Spot, ephemeral, fetched, nodes};
use crate::kube::Pod;
use crate::reference;
use crate::registry::sha256;
use crate::rollout::Pull;
use std::collections::BTreeSet;

const ASKED: usize = 24;

type Site<'a> = Vec<(usize, &'a Pod)>;

fn each<'s, S, P>(sites: &'s [S], parts: &'s [P]) -> impl Iterator<Item = (&'s S, &'s P)> {
    sites.iter().flat_map(move |site| parts.iter().map(move |part| (site, part)))
}

fn present(site: &Site, part: &Part, digest: &str) -> bool {
    let name = ephemeral(digest);
    let same = |(repository, found): (String, String)| repository == part.repository && found == digest;
    let runs = |pod: &Pod| pod.images.iter().filter_map(|(_, id)| reference::image_id(id)).any(same);
    site.iter().any(|(_, pod)| asked(pod, &name) == Some(true) || runs(pod))
}

fn fits(site: &Site, part: &Part, name: &str) -> bool {
    let spot = Spot { pods: site.iter().map(|(_, pod)| *pod).collect() };
    let twin = fetched(&spot, &ephemeral(&part.target.digest), &part.repository);
    let known = release(&part.target);
    fetched(&spot, name, &part.repository).is_none_or(|seen| Some(&seen) == twin.as_ref() || known.contains(&seen))
}

impl<'a> Step<'a> {
    fn sites(&self) -> Vec<Site<'a>> {
        let members = self.input.members.iter().enumerate();
        nodes(members.flat_map(|(seat, member)| member.pods.iter().map(move |pod| (seat, pod))), |(_, pod)| *pod)
    }

    fn owned(&self) -> Vec<(usize, Part<'a>)> {
        let seats = self.seats.iter().enumerate();
        seats.flat_map(|(seat, found)| found.parts().into_iter().map(move |part| (seat, part))).collect()
    }

    fn ask(&mut self, site: &Site, owner: usize, name: String, image: String, digest: String) -> String {
        let sent: Vec<&Pull> = self.seats.iter().flat_map(|seat| &seat.act.pulls).collect();
        let here = |pod: &str| site.iter().any(|(_, other)| other.name == pod);
        let waiting = site.iter().find(|(_, pod)| asked(pod, &name).is_some()).map(|(_, pod)| pod.name.clone());
        let queued = sent.iter().find(|pull| pull.name == name && here(&pull.pod)).map(|pull| pull.pod.clone());
        if let Some(pod) = waiting.or(queued) {
            return pod;
        }
        let room = |(_, pod): &&(usize, &Pod)| free(pod) > sent.iter().filter(|pull| pull.pod == pod.name).count();
        let own = site.iter().filter(|(seat, _)| *seat == owner);
        let others = site.iter().filter(|(seat, _)| *seat != owner);
        let Some((seat, pod)) = own.chain(others).find(room).filter(|_| sent.len() < ASKED) else {
            return site.first().map(|(_, pod)| pod.name.clone()).unwrap_or_default();
        };
        let pull = Pull { pod: pod.name.clone(), name, image, digest };
        for carrier in self.seats.iter_mut().skip(*seat).take(1) {
            carrier.act.pulls.push(pull.clone());
        }
        pull.pod
    }

    pub(super) fn pulls(&mut self) -> BTreeSet<String> {
        let (sites, parts, mut open) = (self.sites(), self.owned(), BTreeSet::new());
        for (site, (owner, part)) in each(&sites, &parts) {
            let wanted = [&part.target.digest, &part.before];
            for digest in wanted.into_iter().filter(|digest| !digest.is_empty()) {
                if !present(site, part, digest) {
                    let image = reference::pinned(&part.plain, digest);
                    open.insert(self.ask(site, *owner, ephemeral(digest), image, digest.clone()));
                }
            }
        }
        open
    }

    pub(super) fn tags(&mut self, run: u64) -> (BTreeSet<String>, BTreeSet<String>) {
        let (sites, parts) = (self.sites(), self.owned());
        let (mut open, mut strange) = (BTreeSet::new(), BTreeSet::new());
        for (site, (owner, part)) in each(&sites, &parts) {
            let name = ephemeral(&sha256(format!("{} {} {run}", part.tagged, part.target.digest)));
            let done = site.iter().find(|(_, pod)| asked(pod, &name) == Some(true)).map(|(_, pod)| pod.name.clone());
            match done {
                Some(_) if fits(site, part, &name) => {}
                Some(pod) => {
                    strange.insert(pod);
                }
                None => {
                    open.insert(self.ask(site, *owner, name, part.plain.clone(), String::new()));
                }
            }
        }
        (open, strange)
    }
}
