//! The words of the end-task confirmation and of the result message. Pure functions, tested
//! without a window.

use seismo_core::end::EndPlan;

/// What the confirmation dialog shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dialog {
    pub title: String,
    pub body: String,
    pub details: String,
    pub caution: String,
    pub confirm_text: String,
    pub can_confirm: bool,
}

/// How many process names the dialog lists before "and N more".
const LISTED: usize = 6;

fn processes(n: usize) -> String {
    if n == 1 {
        "1 process".to_string()
    } else {
        format!("{n} processes")
    }
}

/// Builds the dialog for ending `name` (an app or a single process) with the given plan.
pub fn dialog(name: &str, plan: &EndPlan, tree: bool) -> Dialog {
    if plan.is_refused() {
        let why = plan
            .blocked
            .first()
            .map_or("It is no longer running.", |(_, why)| *why);
        return Dialog {
            title: format!("Seismo will not end {name}"),
            body: why.to_string(),
            details: String::new(),
            caution: String::new(),
            confirm_text: String::new(),
            can_confirm: false,
        };
    }

    let n = plan.to_end.len();
    let mut body = format!(
        "{} will close. Anything not saved in {} is lost.",
        processes(n),
        if n == 1 { "it" } else { "them" }
    );
    if !plan.blocked.is_empty() {
        body.push_str(&format!(
            " {} that Windows needs will keep running.",
            if plan.blocked.len() == 1 {
                "1 protected process".to_string()
            } else {
                format!("{} protected processes", plan.blocked.len())
            }
        ));
    }

    let mut lines: Vec<String> = plan
        .to_end
        .iter()
        .take(LISTED)
        .map(|t| format!("{} · PID {}", t.name, t.key.pid))
        .collect();
    if n > LISTED {
        lines.push(format!("and {} more", n - LISTED));
    }

    Dialog {
        title: if tree {
            format!("End {name} and everything it started?")
        } else {
            format!("End {name}?")
        },
        body,
        details: lines.join("\n"),
        caution: plan.cautions.join(" "),
        confirm_text: if tree {
            "End process tree".to_string()
        } else {
            "End task".to_string()
        },
        can_confirm: true,
    }
}

/// Counts of what happened when the plan was carried out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub ended: usize,
    pub already_gone: usize,
    pub needs_admin: usize,
    pub failed: usize,
}

/// The status-bar message after ending.
pub fn message(name: &str, o: Outcome) -> String {
    let mut parts = Vec::new();
    if o.ended > 0 {
        parts.push(format!("Ended {} of {name}.", processes(o.ended)));
    }
    if o.already_gone > 0 {
        parts.push(format!("{} had already closed.", processes(o.already_gone)));
    }
    if o.needs_admin > 0 {
        parts.push(format!(
            "{} {} administrator rights; restart Seismo as administrator to end {}.",
            processes(o.needs_admin),
            if o.needs_admin == 1 { "needs" } else { "need" },
            if o.needs_admin == 1 { "it" } else { "them" }
        ));
    }
    if o.failed > 0 {
        parts.push(format!("{} could not be ended.", processes(o.failed)));
    }
    if parts.is_empty() {
        return format!("Nothing to end for {name}.");
    }
    parts.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use seismo_core::end::Target;
    use seismo_core::process::ProcessKey;

    fn target(pid: u32, name: &str) -> Target {
        Target {
            key: ProcessKey {
                pid,
                create_time: 1,
            },
            name: name.into(),
        }
    }

    #[test]
    fn ending_one_app_names_it_and_lists_its_processes() {
        let plan = EndPlan {
            to_end: (1..=8).map(|i| target(i, "chrome.exe")).collect(),
            ..Default::default()
        };
        let d = dialog("Google Chrome", &plan, false);
        assert_eq!(d.title, "End Google Chrome?");
        assert!(d.body.starts_with("8 processes will close."));
        assert_eq!(d.details.lines().count(), 7, "six names and a summary line");
        assert!(d.details.ends_with("and 2 more"));
        assert_eq!(d.confirm_text, "End task");
        assert!(d.can_confirm);
    }

    #[test]
    fn a_refused_plan_explains_why_and_offers_no_end_button() {
        let plan = EndPlan {
            blocked: vec![(target(4, "System"), "Windows needs this process.")],
            ..Default::default()
        };
        let d = dialog("System", &plan, false);
        assert_eq!(d.title, "Seismo will not end System");
        assert_eq!(d.body, "Windows needs this process.");
        assert!(!d.can_confirm);
    }

    #[test]
    fn protected_processes_inside_a_tree_are_mentioned() {
        let plan = EndPlan {
            to_end: vec![target(10, "a.exe")],
            blocked: vec![(target(4, "System"), "x")],
            cautions: vec!["The taskbar disappears."],
        };
        let d = dialog("a.exe", &plan, true);
        assert_eq!(d.title, "End a.exe and everything it started?");
        assert!(
            d.body
                .contains("1 process will close. Anything not saved in it is lost.")
        );
        assert!(
            d.body
                .contains("1 protected process that Windows needs will keep running.")
        );
        assert_eq!(d.caution, "The taskbar disappears.");
        assert_eq!(d.confirm_text, "End process tree");
    }

    #[test]
    fn the_message_reports_each_outcome() {
        let m = message(
            "Google Chrome",
            Outcome {
                ended: 22,
                already_gone: 1,
                needs_admin: 0,
                failed: 0,
            },
        );
        assert_eq!(
            m,
            "Ended 22 processes of Google Chrome. 1 process had already closed."
        );
        let m = message(
            "Defender",
            Outcome {
                needs_admin: 1,
                ..Default::default()
            },
        );
        assert_eq!(
            m,
            "1 process needs administrator rights; restart Seismo as administrator to end it."
        );
        assert_eq!(message("x", Outcome::default()), "Nothing to end for x.");
    }
}
