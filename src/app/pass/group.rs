use super::Pass;
use super::visit::Unit;
use crate::app::health;
use crate::decide::group::{self, Member, Place, Plan};
use crate::decide::{GROUP_INVALID, Output};
use crate::kube::{Failure, Workload};
use crate::state::Phase;
use std::collections::HashSet;

struct Seat {
    place: usize,
    unit: Unit,
    out: Output,
}

impl Pass<'_, '_> {
    pub(super) fn teams(&mut self) -> HashSet<String> {
        let due = self.memory.teams.iter().filter(|(_, team)| self.full || team.open);
        let due: Vec<(Place, Vec<Workload>)> = due.map(|(place, team)| (place.clone(), team.members.clone())).collect();
        for (place, members) in &due {
            self.team(place, members);
        }
        let members = self.memory.teams.values().flat_map(|team| &team.members);
        members.map(|member| member.uid.clone()).collect()
    }

    fn team(&mut self, place: &Place, known: &[Workload]) {
        if self.halt() || self.spent(&place.0) {
            return;
        }
        (self.log.now, self.charged) = ((self.wall)(), (self.uptime)());
        let open = self.gathered(place, known);
        self.charge(&place.0, 0);
        if let (Some(open), Some(team)) = (open, self.memory.teams.get_mut(place)) {
            team.open = open;
        }
    }

    fn gathered(&mut self, place: &Place, known: &[Workload]) -> Option<bool> {
        let mut units = Vec::new();
        for workload in known {
            units.extend(self.unit(workload)?);
        }
        let found: Vec<&Workload> = units.iter().map(|unit| &unit.workload).collect();
        let plan = group::plan(&found).filter(|_| units.len() == known.len());
        let witnesses = match &plan {
            Some(plan) => self.witnesses(plan)?,
            None => None,
        };
        let valid = plan.zip(witnesses);
        let mut outs = Vec::new();
        for unit in &mut units {
            unit.grouped = true;
            unit.extra.extend(valid.is_none().then(|| GROUP_INVALID.to_string()));
            self.pods(unit)?;
            outs.push(self.rounds(unit, false)?);
        }
        let Some((plan, witnesses)) = valid else {
            for (unit, out) in units.iter().zip(outs) {
                self.commit(&unit.workload, out, false);
            }
            return Some(false);
        };
        let seats = plan.places.iter().zip(units).zip(outs);
        let mut seats: Vec<Seat> = seats.map(|((place, unit), out)| Seat { place: *place, unit, out }).collect();
        seats.sort_by_key(|seat| seat.place);
        Some(self.stepped(place, &plan, &witnesses, seats))
    }

    fn witnesses(&mut self, plan: &Plan) -> Option<Option<Vec<Workload>>> {
        let mut found = Vec::new();
        for witness in &plan.witnesses {
            match self.api.get(witness) {
                Ok(fresh) => found.push(fresh),
                Err(Failure::Gone) => return Some(None),
                Err(failure) => {
                    self.trouble("workload not read", witness, &failure);
                    return None;
                }
            }
        }
        Some(Some(found))
    }

    fn checks(&mut self, witnesses: &[Workload]) -> Vec<(String, Option<bool>)> {
        let mut seen = Vec::new();
        for witness in witnesses {
            let pods = self.api.pods(witness).map_err(|failure| self.trouble("pods not listed", witness, &failure));
            seen.push((group::key(witness), pods.unwrap_or_default()));
        }
        health::units(self.net, &seen)
    }

    fn stepped(&mut self, place: &Place, plan: &Plan, witnesses: &[Workload], seats: Vec<Seat>) -> bool {
        let uids: Vec<&String> = seats.iter().map(|seat| &seat.unit.workload.uid).collect();
        let pull = self.config.pull_first && !uids.iter().any(|uid| self.memory.refusing.contains_key(*uid));
        let halted = self.memory.halted.iter().any(|(uid, home)| *home == place.0 && !uids.contains(&uid));
        let stamps = seats.iter().filter_map(|seat| seat.out.state.group.as_ref());
        let phase = stamps.map(|stamp| stamp.phase).max().unwrap_or_default();
        let checked = matches!(phase, Phase::Pull | Phase::Tag | Phase::Roll) && !self.config.dry_run;
        let units = if checked { self.checks(witnesses) } else { Vec::new() };
        let held = self.memory.teams.get(place).is_some_and(|team| team.open);
        let members = seats.iter().map(|seat| {
            let pods = seat.unit.pods.as_deref().unwrap_or_default();
            Member::new(&seat.unit.workload, pods, &seat.out, pull, halted)
        });
        let output = group::step(&group::Input {
            now: self.log.now,
            members: members.collect(),
            witnesses: witnesses.iter().collect(),
            units,
            rollback: plan.rollback,
            monitor: seats.iter().any(|seat| group::watching(&seat.unit.workload, pull, &self.settings)),
            capacity: held || self.taken() < self.config.max_rollouts as usize,
            settings: &self.settings,
        });
        let merged = seats.into_iter().zip(output.members).enumerate().map(|(index, (seat, act))| {
            let own = output.reports.iter().filter(|(member, _)| *member == index).map(|(_, report)| report.clone());
            let (reports, write) = (seat.out.reports.into_iter().chain(own).collect(), seat.out.write || act.write);
            let (state, pulls, roll, streaks) = (act.state, act.pulls, act.roll, seat.out.streaks);
            (seat.unit, Output { state, write, pulls, roll, reports, streaks, ..Output::default() })
        });
        let mut merged: Vec<(Unit, Output)> = merged.collect();
        if output.reverse {
            merged.reverse();
        }
        for (unit, out) in merged {
            self.commit(&unit.workload, out, false);
        }
        output.open
    }
}
