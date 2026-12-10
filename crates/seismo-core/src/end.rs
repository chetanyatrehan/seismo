//! Planning which processes to end, before anything is ended.
//!
//! "End task" on an app ends all its processes. "End process tree" also ends every process
//! they started, children first, so a parent cannot start a replacement while its children
//! are being ended. The plan checks the protection rules for every process and is shown to
//! the user in the confirmation dialog.

use std::collections::{HashMap, HashSet};

use crate::process::{Pid, ProcessKey, ProcessSample};
use crate::protect::{Protection, ProtectionInput, protection};

/// The children of each process. A process only counts as a child if it started after its
/// parent: Windows reuses process IDs, so a "parent ID" can belong to a newer, unrelated
/// process that got the same ID after the real parent exited.
pub fn children_of(processes: &[ProcessSample]) -> HashMap<ProcessKey, Vec<ProcessKey>> {
    let by_pid: HashMap<Pid, &ProcessSample> = processes.iter().map(|p| (p.pid, p)).collect();
    let mut out: HashMap<ProcessKey, Vec<ProcessKey>> = HashMap::new();
    for p in processes {
        if p.pid == p.parent_pid || p.pid == 0 {
            continue;
        }
        if let Some(parent) = by_pid.get(&p.parent_pid)
            && parent.create_time <= p.create_time
        {
            out.entry(parent.key()).or_default().push(p.key());
        }
    }
    out
}

/// The roots and all their descendants, ordered so every process comes after all of its
/// descendants (children first). Each process appears once.
pub fn with_descendants(processes: &[ProcessSample], roots: &[ProcessKey]) -> Vec<ProcessKey> {
    let children = children_of(processes);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for root in roots {
        visit(*root, &children, &mut seen, &mut out);
    }
    out
}

/// Adds `key` and its descendants to `out`, each child before its parent. A stack instead
/// of recursion, so a very long chain of child processes cannot overflow the stack.
fn visit(
    key: ProcessKey,
    children: &HashMap<ProcessKey, Vec<ProcessKey>>,
    seen: &mut HashSet<ProcessKey>,
    out: &mut Vec<ProcessKey>,
) {
    if !seen.insert(key) {
        return;
    }
    // Each entry is a process and how many of its children were visited so far.
    let mut stack = vec![(key, 0usize)];
    while let Some((current, next)) = stack.pop() {
        let kids = children.get(&current).map(Vec::as_slice).unwrap_or(&[]);
        match kids.get(next) {
            Some(child) => {
                stack.push((current, next + 1));
                if seen.insert(*child) {
                    stack.push((*child, 0));
                }
            }
            None => out.push(current),
        }
    }
}

/// One process in a plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub key: ProcessKey,
    pub name: String,
}

/// What would happen if the user confirms.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EndPlan {
    /// Processes that will be ended, in this order.
    pub to_end: Vec<Target>,
    /// Processes Seismo refuses to end, with the reason.
    pub blocked: Vec<(Target, &'static str)>,
    /// Side effects to explain in the confirmation, without duplicates.
    pub cautions: Vec<&'static str>,
}

impl EndPlan {
    /// Nothing can be ended: the dialog only explains why.
    pub fn is_refused(&self) -> bool {
        self.to_end.is_empty()
    }
}

/// Facts the protection rules need that the snapshot does not hold.
pub struct PlanContext<'a> {
    pub own_pid: Pid,
    pub windows_dir: &'a str,
    /// Exe path for a process, if it can be read.
    pub exe_path: &'a dyn Fn(Pid) -> Option<String>,
    /// Whether the current user can open a process to end it; asked only for Windows
    /// names whose path is unknown.
    pub user_can_end: &'a dyn Fn(Pid) -> bool,
}

/// Builds the plan for ending `keys` (already in the order they should be ended).
pub fn plan(processes: &[ProcessSample], keys: &[ProcessKey], ctx: &PlanContext<'_>) -> EndPlan {
    let by_key: HashMap<ProcessKey, &ProcessSample> =
        processes.iter().map(|p| (p.key(), p)).collect();
    let mut plan = EndPlan::default();
    for key in keys {
        // A process that exited since the snapshot is simply skipped.
        let Some(p) = by_key.get(key) else { continue };
        let path = (ctx.exe_path)(p.pid);
        let input = ProtectionInput {
            pid: p.pid,
            name: &p.name,
            exe_path: path.as_deref(),
            user_can_end: crate::protect::needs_end_check(&p.name, path.as_deref())
                .then(|| (ctx.user_can_end)(p.pid)),
            own_pid: ctx.own_pid,
            windows_dir: ctx.windows_dir,
        };
        let target = Target {
            key: *key,
            name: p.name.clone(),
        };
        match protection(&input) {
            Protection::Blocked(why) => plan.blocked.push((target, why)),
            Protection::Caution(why) => {
                if !plan.cautions.contains(&why) {
                    plan.cautions.push(why);
                }
                plan.to_end.push(target);
            }
            Protection::Normal => plan.to_end.push(target),
        }
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: Pid, parent: Pid, created: u64, name: &str) -> ProcessSample {
        ProcessSample {
            pid,
            parent_pid: parent,
            create_time: created,
            name: name.into(),
            ..Default::default()
        }
    }

    fn key(pid: Pid, created: u64) -> ProcessKey {
        ProcessKey {
            pid,
            create_time: created,
        }
    }

    fn tree() -> Vec<ProcessSample> {
        vec![
            p(4, 0, 1, "System"),
            p(100, 50, 10, "chrome.exe"),
            p(101, 100, 11, "chrome.exe"),
            p(102, 100, 12, "chrome.exe"),
            p(103, 101, 13, "crashpad.exe"),
            p(200, 1, 20, "explorer.exe"),
        ]
    }

    const NO_PATH: &dyn Fn(Pid) -> Option<String> = &|_| None;
    const CANNOT_END: &dyn Fn(Pid) -> bool = &|_| false;

    fn ctx() -> PlanContext<'static> {
        PlanContext {
            own_pid: 999,
            windows_dir: r"C:\Windows",
            exe_path: NO_PATH,
            user_can_end: CANNOT_END,
        }
    }

    #[test]
    fn a_very_deep_chain_of_children_does_not_overflow() {
        // 100,000 generations: recursion would overflow the stack long before this.
        let n: Pid = 100_000;
        let ps: Vec<ProcessSample> = (1..=n)
            .map(|pid| p(pid + 10, pid + 9, 1, "x.exe"))
            .collect();
        let order = with_descendants(&ps, &[key(11, 1)]);
        assert_eq!(order.len(), n as usize);
        assert_eq!(
            order.first(),
            Some(&key(n + 10, 1)),
            "the deepest child comes first"
        );
        assert_eq!(order.last(), Some(&key(11, 1)), "the root comes last");
    }

    #[test]
    fn descendants_come_before_their_parents() {
        let order = with_descendants(&tree(), &[key(100, 10)]);
        let pos = |k: ProcessKey| order.iter().position(|x| *x == k).unwrap();
        assert_eq!(order.len(), 4);
        assert!(
            pos(key(103, 13)) < pos(key(101, 11)),
            "grandchild before child"
        );
        assert!(pos(key(101, 11)) < pos(key(100, 10)) && pos(key(102, 12)) < pos(key(100, 10)));
        assert_eq!(*order.last().unwrap(), key(100, 10));
    }

    #[test]
    fn a_reused_parent_id_does_not_adopt_older_processes() {
        // Process 300 started (time 5) before the current process 100 (time 10) existed, so its
        // parent was an earlier process that also had ID 100.
        let mut ps = tree();
        ps.push(p(300, 100, 5, "old-orphan.exe"));
        let order = with_descendants(&ps, &[key(100, 10)]);
        assert!(!order.contains(&key(300, 5)));
    }

    #[test]
    fn roots_listed_twice_are_ended_once() {
        let order = with_descendants(&tree(), &[key(101, 11), key(100, 10)]);
        assert_eq!(order.len(), 4);
    }

    #[test]
    fn the_plan_blocks_critical_processes_and_ends_the_rest() {
        let plan = plan(&tree(), &[key(4, 1), key(101, 11)], &ctx());
        assert_eq!(plan.to_end.len(), 1);
        assert_eq!(plan.to_end[0].name, "chrome.exe");
        assert_eq!(plan.blocked.len(), 1);
        assert_eq!(plan.blocked[0].0.name, "System");
        assert!(!plan.is_refused());
    }

    #[test]
    fn a_plan_with_only_blocked_processes_is_refused() {
        let plan = plan(&tree(), &[key(4, 1)], &ctx());
        assert!(plan.is_refused());
    }

    #[test]
    fn cautions_are_listed_once() {
        let mut ps = tree();
        ps.push(p(201, 1, 21, "explorer.exe"));
        let plan = plan(&ps, &[key(200, 20), key(201, 21)], &ctx());
        assert_eq!(plan.to_end.len(), 2);
        assert_eq!(plan.cautions.len(), 1);
    }

    #[test]
    fn processes_that_already_exited_are_skipped() {
        let plan = plan(&tree(), &[key(555, 1)], &ctx());
        assert!(plan.to_end.is_empty() && plan.blocked.is_empty());
    }

    #[test]
    fn the_exe_path_decides_whether_a_system_name_is_real() {
        let ps = vec![p(700, 1, 1, "csrss.exe")];
        let fake: &dyn Fn(Pid) -> Option<String> = &|_| Some(r"C:\Users\me\csrss.exe".into());
        let c = PlanContext {
            own_pid: 999,
            windows_dir: r"C:\Windows",
            exe_path: fake,
            user_can_end: CANNOT_END,
        };
        assert_eq!(
            plan(&ps, &[key(700, 1)], &c).to_end.len(),
            1,
            "an impostor can be ended"
        );
        assert!(
            plan(&ps, &[key(700, 1)], &ctx()).is_refused(),
            "an unreadable one is protected"
        );
    }
}
