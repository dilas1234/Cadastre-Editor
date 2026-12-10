//! Aumentum workflow rules, as pure functions (no database), so each rule is unit-tested.
//!
//! A job type is a directed graph of tasks (`wf_task_flow` edges). A job instance sits on one
//! task at a time and moves only along an edge from it; a task with several outgoing edges is a
//! branch (or a rework loop back to an earlier task). A job completes from its job type's end
//! task, or from a task whose only continuation is "end" (`next_task_id` NULL).

use std::collections::BTreeSet;

/// One edge of a job type's task graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edge {
    pub task_id: i32,
    /// `None`: this task can end the job.
    pub next_task_id: Option<i32>,
}

/// The tasks a job on `current` may move to next, in ascending id order (deduplicated).
pub fn next_tasks(edges: &[Edge], current: i32) -> Vec<i32> {
    edges
        .iter()
        .filter(|e| e.task_id == current)
        .filter_map(|e| e.next_task_id)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// Whether a job on `current` may be completed: it is the job type's end task, or the graph marks
/// `current` as ending the job.
pub fn can_complete(edges: &[Edge], end_task_id: Option<i32>, current: i32) -> bool {
    end_task_id == Some(current) || edges.iter().any(|e| e.task_id == current && e.next_task_id.is_none())
}

/// The task hops of the shortest directed path from `start` (exclusive) to `goal` (inclusive), or
/// `None` if `goal` is unreachable. `start == goal` yields an empty path. Used to fast-track a job
/// straight to its commit task (or on to its end) without the user stepping through each task.
pub fn path_to(edges: &[Edge], start: i32, goal: i32) -> Option<Vec<i32>> {
    use std::collections::{BTreeMap, VecDeque};
    if start == goal {
        return Some(vec![]);
    }
    let mut prev: BTreeMap<i32, i32> = BTreeMap::new();
    let mut seen: BTreeSet<i32> = BTreeSet::from([start]);
    let mut queue: VecDeque<i32> = VecDeque::from([start]);
    while let Some(cur) = queue.pop_front() {
        for next in next_tasks(edges, cur) {
            if !seen.insert(next) {
                continue;
            }
            prev.insert(next, cur);
            if next == goal {
                let mut path = vec![goal];
                let mut c = goal;
                while let Some(&p) = prev.get(&c) {
                    if p == start {
                        break;
                    }
                    path.push(p);
                    c = p;
                }
                path.reverse();
                return Some(path);
            }
            queue.push_back(next);
        }
    }
    None
}

/// What a request to advance a job resolves to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Advance {
    /// Move to this task.
    To(i32),
    /// Complete the job.
    Complete,
}

/// Why an advance was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AdvanceError {
    /// The job is not open (completed, ended, ...), so it cannot move.
    NotOpen,
    /// The requested task does not follow the current task in this job type.
    NotANextTask { requested: i32, allowed: Vec<i32> },
    /// No target was given and the job cannot complete from here; one of these must be chosen.
    ChooseNextTask { allowed: Vec<i32> },
}

/// Resolve an advance request.
///
/// * `to` = `Some(task)`: move there, which must be a next task of `current`.
/// * `to` = `None`: complete the job if allowed here; else, if exactly one next task exists,
///   move to it (the common linear step); else the caller must choose.
pub fn resolve_advance(
    edges: &[Edge],
    end_task_id: Option<i32>,
    current: i32,
    is_open: bool,
    to: Option<i32>,
) -> Result<Advance, AdvanceError> {
    if !is_open {
        return Err(AdvanceError::NotOpen);
    }
    let allowed = next_tasks(edges, current);
    match to {
        Some(t) if allowed.contains(&t) => Ok(Advance::To(t)),
        Some(t) => Err(AdvanceError::NotANextTask { requested: t, allowed }),
        None if can_complete(edges, end_task_id, current) => Ok(Advance::Complete),
        None if allowed.len() == 1 => Ok(Advance::To(allowed[0])),
        None => Err(AdvanceError::ChooseNextTask { allowed }),
    }
}

/// Whether a user may act on a task.
///
/// `permitted` are the principals granted the task (`wf_task_permission`); `user_sids` are the
/// user's own sid plus every group it belongs to (directly or through nesting). A task with no
/// grants at all is unrestricted, as in Aumentum. Administrators may always act.
pub fn may_act(permitted: &[i32], user_sids: &[i32], is_admin: bool) -> bool {
    is_admin || permitted.is_empty() || permitted.iter().any(|s| user_sids.contains(s))
}

/// The sids a user acts as: itself plus all groups reachable through `membership`
/// (`(group_sid, member_sid)` pairs; groups may nest).
pub fn effective_sids(user_sid: i32, membership: &[(i32, i32)]) -> Vec<i32> {
    let mut out: BTreeSet<i32> = BTreeSet::from([user_sid]);
    loop {
        let before = out.len();
        for (group, member) in membership {
            if out.contains(member) {
                out.insert(*group);
            }
        }
        if out.len() == before {
            return out.into_iter().collect();
        }
    }
}

/// The third send-back of a job to the same task for the same reason goes to a supervisor (the job
/// is put on hold) instead of going back again.
pub const SEND_BACK_LIMIT: usize = 3;

/// Where a job on `current` may be sent back to: the tasks it has been through (`history`, oldest
/// first) and the job type's extra routes from `current` (`routes`), except `current` itself, its
/// next tasks (those are a normal Advance, e.g. Review → Plot rework), and tasks from which the
/// workflow cannot come back to `current` (the job must return to the sender). Oldest first, once
/// each.
pub fn return_targets(edges: &[Edge], history: &[i32], routes: &[i32], current: i32) -> Vec<i32> {
    let next = next_tasks(edges, current);
    let mut out: Vec<i32> = Vec::new();
    for &t in history.iter().chain(routes) {
        if t == current || next.contains(&t) || out.contains(&t) {
            continue;
        }
        if path_to(edges, t, current).is_some() {
            out.push(t);
        }
    }
    out
}

/// Why a send-back was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReturnError {
    /// The job cannot be sent back anywhere from here.
    NoTargets,
    /// The requested task is not one of the targets.
    NotATarget { requested: i32, allowed: Vec<i32> },
    /// No task was given and the reason names none: one of these must be chosen.
    ChooseTarget { allowed: Vec<i32> },
}

/// Resolve a send-back's destination: the requested task (must be a target); else the reason's
/// default (`default`, the job's first task of the reason's unit, if it is a target); else the only
/// target.
pub fn resolve_return(targets: &[i32], requested: Option<i32>, default: Option<i32>) -> Result<i32, ReturnError> {
    if targets.is_empty() {
        return Err(ReturnError::NoTargets);
    }
    match requested {
        Some(t) if targets.contains(&t) => Ok(t),
        Some(t) => Err(ReturnError::NotATarget { requested: t, allowed: targets.to_vec() }),
        None => match default.filter(|d| targets.contains(d)) {
            Some(d) => Ok(d),
            None if targets.len() == 1 => Ok(targets[0]),
            None => Err(ReturnError::ChooseTarget { allowed: targets.to_vec() }),
        },
    }
}

/// Whether this send-back (after `earlier` ones of the same job, to the same task, for the same
/// reason, since a supervisor last resumed it) is escalated instead of sent.
pub fn escalates(earlier: usize) -> bool {
    earlier + 1 >= SEND_BACK_LIMIT
}

/// The send-back reason a failed system check suggests (the dialog pre-selects it).
pub fn reason_for_check(check: &str) -> Option<&'static str> {
    match check {
        "title" => Some("registry_link"),
        "drop_point" => Some("duplicate_parcel"),
        "fabric_overlap" | "aumentum" | "near_miss" | "near_corners" => Some("shape_wrong"),
        _ => None,
    }
}

/// Parse Aumentum's `Step.commands` text (`<command>X</command>...`) into the ordered tool list.
pub fn parse_commands(xml: &str) -> Vec<String> {
    xml.split("<command>")
        .skip(1)
        .filter_map(|part| part.split("</command>").next())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Aumentum job type 9, "Deed Plan Creationv2", exactly as wftaskflow stores it:
    /// 10 Search -> 13 Plot | 12 TDP; 13 Plot -> 14 Review; 14 Review -> 9 Commit | 13 Plot (rework);
    /// 9 Commit -> 12 TDP. End task 12.
    fn deed_plan_v2() -> Vec<Edge> {
        [(10, 13), (13, 14), (14, 9), (9, 12), (14, 13), (10, 12)]
            .into_iter()
            .map(|(t, n)| Edge { task_id: t, next_task_id: Some(n) })
            .collect()
    }

    #[test]
    fn send_back_goes_to_earlier_tasks_that_lead_back_to_the_sender() {
        let g = deed_plan_v2();
        // WF-16571's history: Search, Plot, Review, Commit, then the plan (12).
        let history = [10, 13, 14, 9, 12];
        assert_eq!(return_targets(&g, &history, &[], 12), vec![10, 13, 14, 9]);
        // From Review, Plot is a next task (rework): that is an Advance, not a send-back.
        assert_eq!(return_targets(&g, &[10, 13, 14], &[], 14), vec![10]);
        // A task that cannot lead back to the sender is no target (12 is the end).
        assert_eq!(return_targets(&g, &[10, 12], &[], 13), vec![10]);
        // A configured route adds a task the job never passed.
        assert_eq!(return_targets(&g, &[10, 12], &[13], 12), vec![10, 13]);
        assert_eq!(return_targets(&g, &[12], &[], 12), Vec::<i32>::new());
    }

    #[test]
    fn send_back_target_is_the_request_then_the_reasons_unit_then_the_only_one() {
        assert_eq!(resolve_return(&[10, 13], Some(13), Some(10)), Ok(13));
        assert_eq!(resolve_return(&[10, 13], Some(14), None), Err(ReturnError::NotATarget { requested: 14, allowed: vec![10, 13] }));
        assert_eq!(resolve_return(&[10, 13], None, Some(13)), Ok(13));
        assert_eq!(resolve_return(&[10, 13], None, Some(99)), Err(ReturnError::ChooseTarget { allowed: vec![10, 13] }));
        assert_eq!(resolve_return(&[13], None, None), Ok(13));
        assert_eq!(resolve_return(&[], Some(13), None), Err(ReturnError::NoTargets));
    }

    #[test]
    fn the_third_send_back_for_the_same_reason_escalates() {
        assert!(!escalates(0));
        assert!(!escalates(1));
        assert!(escalates(2));
        assert_eq!(reason_for_check("title"), Some("registry_link"));
        assert_eq!(reason_for_check("transaction"), None);
    }

    #[test]
    fn next_tasks_follow_the_graph_including_branches_and_rework() {
        let g = deed_plan_v2();
        assert_eq!(next_tasks(&g, 10), vec![12, 13]); // branch: plot first, or straight to the plan
        assert_eq!(next_tasks(&g, 14), vec![9, 13]); // review: commit, or back to plotting
        assert_eq!(next_tasks(&g, 12), Vec::<i32>::new());
    }

    #[test]
    fn path_to_takes_the_shortest_route_to_the_commit_task_and_on_to_the_end() {
        let g = deed_plan_v2();
        // Plot(13) -> Review(14) -> Commit(9); the hops exclude the start, include the goal.
        assert_eq!(path_to(&g, 13, 9), Some(vec![14, 9]));
        assert_eq!(path_to(&g, 9, 9), Some(vec![])); // already there
        assert_eq!(path_to(&g, 9, 12), Some(vec![12])); // commit -> end
        assert_eq!(path_to(&g, 10, 9), Some(vec![13, 14, 9])); // from the start task
        assert_eq!(path_to(&g, 12, 9), None); // the end task reaches nothing
    }

    #[test]
    fn advance_moves_only_along_an_edge() {
        let g = deed_plan_v2();
        assert_eq!(resolve_advance(&g, Some(12), 14, true, Some(13)), Ok(Advance::To(13)));
        assert_eq!(
            resolve_advance(&g, Some(12), 13, true, Some(9)),
            Err(AdvanceError::NotANextTask { requested: 9, allowed: vec![14] })
        );
    }

    #[test]
    fn advance_without_a_target_takes_the_only_path_or_asks() {
        let g = deed_plan_v2();
        assert_eq!(resolve_advance(&g, Some(12), 13, true, None), Ok(Advance::To(14)));
        assert_eq!(
            resolve_advance(&g, Some(12), 14, true, None),
            Err(AdvanceError::ChooseNextTask { allowed: vec![9, 13] })
        );
    }

    #[test]
    fn the_end_task_completes_the_job_and_closed_jobs_do_not_move() {
        let g = deed_plan_v2();
        assert!(can_complete(&g, Some(12), 12));
        assert!(!can_complete(&g, Some(12), 9));
        assert_eq!(resolve_advance(&g, Some(12), 12, true, None), Ok(Advance::Complete));
        assert_eq!(resolve_advance(&g, Some(12), 12, false, None), Err(AdvanceError::NotOpen));
        // A NULL next task also marks an ending task (job types 1-4 are single-task).
        let single = vec![Edge { task_id: 1, next_task_id: None }];
        assert_eq!(resolve_advance(&single, None, 1, true, None), Ok(Advance::Complete));
    }

    #[test]
    fn permissions_come_from_the_user_and_its_nested_groups() {
        // 101 is in group 1 ("users"); group 1 is in group 3 ("everyone").
        let membership = [(1, 101), (3, 1)];
        let sids = effective_sids(101, &membership);
        assert_eq!(sids, vec![1, 3, 101]);
        assert!(may_act(&[3], &sids, false)); // granted to everyone
        assert!(!may_act(&[2], &sids, false)); // admins only
        assert!(may_act(&[2], &sids, true)); // an administrator always may
        assert!(may_act(&[], &sids, false)); // no grants: unrestricted
    }

    #[test]
    fn step_commands_parse_in_order() {
        let xml = "<command>{52D2FA3A-60EF-43bd-A7F9-61C247312080}</command><command>Ils.MultiCadastre.Desktop.SaveLayoutCommand</command>";
        assert_eq!(parse_commands(xml), vec!["{52D2FA3A-60EF-43bd-A7F9-61C247312080}", "Ils.MultiCadastre.Desktop.SaveLayoutCommand"]);
        assert!(parse_commands("").is_empty());
    }
}
