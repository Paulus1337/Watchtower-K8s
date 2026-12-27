mod ends;
mod phases;
mod plan;
mod pulls;
mod seat;
mod turn;

use super::Settings;
use super::codes::ROLLED_BACK;
use crate::kube::{Container, Pod, Workload};
use crate::report::{self, Report};
use crate::rollout::{self, Pull, Roll};
use crate::state::{self, Phase, State, Target};

pub use plan::{forbids, key, place, plan, watching};

pub const QUIET: u64 = 600;
pub const GRACE: u64 = 180;
pub const HOLD: i64 = 600;
pub const UPDATED: &str = report::UPDATED;
pub const PULL_FAILED: &str = "PullFailed";
pub const FAILED: &str = "Failed";
pub const TAKEN_BACK: &str = ROLLED_BACK;
pub const BACK_FAILED: &str = report::ROLLBACK_FAILED;
pub const HELD: &str = "Held";
const BACK: usize = 900;

pub type Place = (String, String);

type Wait = (&'static str, String);

pub struct Member<'a> {
    pub key: String,
    pub workload: &'a Workload,
    pub state: State,
    pub pods: &'a [Pod],
    pub failed: bool,
    pub codes: Vec<String>,
}

pub struct Input<'a> {
    pub now: u64,
    pub members: Vec<Member<'a>>,
    pub witnesses: Vec<&'a Workload>,
    pub units: Vec<(String, Option<bool>)>,
    pub rollback: bool,
    pub monitor: bool,
    pub capacity: bool,
    pub settings: &'a Settings,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Act {
    pub state: State,
    pub write: bool,
    pub pulls: Vec<Pull>,
    pub roll: Option<Roll>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Output {
    pub members: Vec<Act>,
    pub reports: Vec<(usize, Report)>,
    pub open: bool,
    pub reverse: bool,
}

pub struct Plan {
    pub places: Vec<usize>,
    pub witnesses: Vec<Workload>,
    pub rollback: bool,
}

struct Part<'a> {
    container: &'a Container,
    repository: String,
    tagged: String,
    plain: String,
    target: Target,
    before: String,
}

struct Seat<'a> {
    member: &'a Member<'a>,
    now: u64,
    act: Act,
    reports: Vec<Report>,
}

struct Step<'a> {
    input: &'a Input<'a>,
    seats: Vec<Seat<'a>>,
    reverse: bool,
}

pub fn step(input: &Input) -> Output {
    let seats = input.members.iter().map(|member| {
        let act = Act { state: member.state.clone(), ..Act::default() };
        Seat { member, now: input.now, act, reports: Vec::new() }
    });
    let mut step = Step { input, seats: seats.collect(), reverse: false };
    let (run, phase) = step.open();
    if phase != Phase::Idle {
        step.align(run, phase);
    }
    match phase {
        Phase::Idle => step.idle(),
        _ if input.monitor => step.halt(&step.first(), "a member is only monitored"),
        Phase::Pull => step.pull(),
        Phase::Tag => step.tag(),
        Phase::Roll => step.roll(),
        Phase::Back => step.back(),
    }
    let mut output = Output { open: step.open().1 != Phase::Idle, reverse: step.reverse, ..Output::default() };
    for (index, seat) in step.seats.into_iter().enumerate() {
        output.reports.extend(seat.reports.into_iter().map(|report| (index, report)));
        let write = seat.act.state != seat.member.state;
        output.members.push(Act { write, ..seat.act });
    }
    output
}

fn available(workload: &Workload) -> bool {
    rollout::complete(workload) && rollout::up(workload) >= rollout::wanted(workload)
}

fn steady(pod: &Pod, now: u64, time: u64) -> bool {
    pod.ready && pod.since.is_some_and(|since| since.saturating_add(time) <= now)
}

fn release(target: &Target) -> Vec<String> {
    [vec![target.digest.clone()], state::digests(&target.content)].concat()
}
