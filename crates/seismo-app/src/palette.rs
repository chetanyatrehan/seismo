//! The command palette (Ctrl+K): the list of commands and how a query matches them. Pure
//! functions, tested without the UI; `docs/decisions/0005-command-palette.md` has the
//! rules.

use seismo_core::group::AppGroup;
use seismo_history::Metric;

/// The pages the palette can open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageId {
    Live,
    Rewind,
    Startup,
    Why,
    Alerts,
    Settings,
}

/// What a command does.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Page(PageId),
    /// Select an app (by row ID) in the live view.
    ShowApp(String),
    /// Open the end-task confirmation for an app.
    EndApp(String),
    /// Show Rewind with the span at this index of `rewind::SPANS`.
    RewindSpan(usize),
    /// Show a spike in Rewind: its start and what it was about.
    RewindEvent(i64, Metric),
    ToggleTheme,
    ToggleGraphs,
    ToggleAlerts,
    RefreshStartup,
    DeleteHistory,
    Quit,
}

/// Groups, in the order they are listed when scores tie.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    GoTo,
    App,
    Rewind,
    Setting,
    Seismo,
}

impl Group {
    pub fn label(self) -> &'static str {
        match self {
            Group::GoTo => "Go to",
            Group::App => "App",
            Group::Rewind => "Rewind",
            Group::Setting => "Setting",
            Group::Seismo => "Seismo",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Command {
    pub action: Action,
    pub group: Group,
    pub title: String,
    /// A shortcut or a number shown on the right, for example "1" or "12% CPU".
    pub hint: String,
    /// More words people may type, for example "theme" for the dark look.
    pub keywords: String,
    /// Breaks ties within a group: apps by their CPU use.
    pub weight: f64,
    /// Shown when nothing is typed yet.
    pub suggested: bool,
}

/// A spike from Rewind, already put in words by the caller (it knows the time zone).
pub struct EventItem {
    pub start: i64,
    pub metric: Metric,
    /// For example "CPU 100% · Node.js at 11:44".
    pub label: String,
}

/// What the commands depend on.
pub struct Context<'a> {
    pub groups: &'a [AppGroup],
    /// Seismo's own process: its row is left out (Seismo does not end itself).
    pub own_pid: u32,
    pub dark: bool,
    pub graphs: bool,
    pub alerts: bool,
    /// How many Rewind spans are kept (see `rewind::spans_for`).
    pub spans: usize,
    pub events: &'a [EventItem],
}

/// Busy apps suggested before anything is typed.
const SUGGESTED_APPS: usize = 5;
/// The most results listed.
pub const MAX_RESULTS: usize = 50;

fn command(action: Action, group: Group, title: &str, hint: &str, keywords: &str) -> Command {
    Command {
        action,
        group,
        title: title.to_string(),
        hint: hint.to_string(),
        keywords: keywords.to_string(),
        weight: 0.0,
        suggested: false,
    }
}

/// Every command, in the order they are listed when nothing is typed.
pub fn commands(ctx: &Context<'_>) -> Vec<Command> {
    let mut out = vec![
        command(
            Action::Page(PageId::Live),
            Group::GoTo,
            "Live view",
            "1",
            "processes apps task manager now",
        ),
        command(
            Action::Page(PageId::Rewind),
            Group::GoTo,
            "Rewind",
            "2",
            "history timeline past earlier",
        ),
        command(
            Action::Page(PageId::Startup),
            Group::GoTo,
            "Startup",
            "3",
            "boot sign-in startup apps",
        ),
        command(
            Action::Page(PageId::Why),
            Group::GoTo,
            "Why is my PC slow?",
            "4",
            "slow problems diagnose answer",
        ),
        command(
            Action::Page(PageId::Alerts),
            Group::GoTo,
            "Alerts",
            "",
            "notifications",
        ),
        command(
            Action::Page(PageId::Settings),
            Group::GoTo,
            "Settings",
            "",
            "options preferences",
        ),
    ];
    for c in &mut out {
        c.suggested = true;
    }

    let mut apps: Vec<&AppGroup> = ctx
        .groups
        .iter()
        .filter(|g| !g.members.iter().any(|m| m.key.pid == ctx.own_pid))
        .collect();
    apps.sort_by(|a, b| b.cpu_percent.total_cmp(&a.cpu_percent));
    let busiest: Vec<&str> = apps
        .iter()
        .take(SUGGESTED_APPS)
        .map(|g| g.id.as_str())
        .collect();
    for g in &apps {
        let processes = g.members.len();
        let hint = format!(
            "{:.0}% CPU · {}",
            g.cpu_percent,
            seismo_core::format::memory(g.memory)
        );
        let words = format!(
            "{} {}",
            g.image_name,
            g.subtitle.clone().unwrap_or_default()
        );
        let mut show = command(
            Action::ShowApp(g.id.clone()),
            Group::App,
            &format!("Show {}", with_count(&g.title, processes)),
            &hint,
            &words,
        );
        show.weight = g.cpu_percent;
        show.suggested = busiest.contains(&g.id.as_str());
        let mut end = command(
            Action::EndApp(g.id.clone()),
            Group::App,
            &format!("End {}…", with_count(&g.title, processes)),
            "",
            &format!("{words} kill close stop task"),
        );
        end.weight = g.cpu_percent - 1_000.0;
        out.push(show);
        out.push(end);
    }

    for (i, (label, _)) in crate::rewind::SPANS.iter().take(ctx.spans).enumerate() {
        out.push(command(
            Action::RewindSpan(i),
            Group::Rewind,
            &format!("Rewind: the last {}", span_words(label)),
            label,
            "history timeline",
        ));
    }
    for e in ctx.events {
        out.push(command(
            Action::RewindEvent(e.start, e.metric),
            Group::Rewind,
            &format!("Rewind: {}", e.label),
            "",
            "spike event history",
        ));
    }

    out.extend([
        command(
            Action::ToggleTheme,
            Group::Setting,
            if ctx.dark {
                "Switch to the light look"
            } else {
                "Switch to the dark look"
            },
            "",
            "theme dark light mode colour color",
        ),
        command(
            Action::ToggleGraphs,
            Group::Setting,
            if ctx.graphs {
                "Turn the graphs off"
            } else {
                "Turn the graphs on"
            },
            "",
            "strips charts",
        ),
        command(
            Action::ToggleAlerts,
            Group::Setting,
            if ctx.alerts {
                "Turn alerts off"
            } else {
                "Turn alerts on"
            },
            "",
            "notifications",
        ),
        command(
            Action::RefreshStartup,
            Group::Seismo,
            "Refresh the startup list",
            "",
            "boot reload",
        ),
        command(
            Action::DeleteHistory,
            Group::Seismo,
            "Delete history…",
            "",
            "clear rewind erase",
        ),
        command(Action::Quit, Group::Seismo, "Quit Seismo", "", "exit close"),
    ]);
    out
}

/// "Google Chrome (21)" for an app with several processes.
fn with_count(title: &str, processes: usize) -> String {
    if processes > 1 {
        format!("{title} ({processes})")
    } else {
        title.to_string()
    }
}

/// "1 h" becomes "hour", "6 h" "6 hours", "3 d" "3 days".
fn span_words(label: &str) -> String {
    match label {
        "1 h" => "hour".into(),
        "24 h" => "24 hours".into(),
        l => l.replace(" h", " hours").replace(" d", " days"),
    }
}

/// Where a match starts in a word: the start of the text, or after a space or punctuation.
fn is_word_start(text: &[char], i: usize) -> bool {
    i == 0 || matches!(text[i - 1], ' ' | '(' | '-' | '.' | ':' | '/' | '_' | '·')
}

/// How well one term matches `text` (both lower case), or `None` if it does not: the text
/// starts with it, a word starts with it, it is inside a word, or its letters appear in
/// order with gaps.
fn term_score(term: &str, text: &str) -> Option<i32> {
    if term.is_empty() {
        return Some(0);
    }
    if text.starts_with(term) {
        return Some(1_000);
    }
    let chars: Vec<char> = text.chars().collect();
    let t: Vec<char> = term.chars().collect();
    let mut contained = None;
    for i in 0..chars.len() {
        if chars[i..].starts_with(&t) {
            if is_word_start(&chars, i) {
                return Some(800);
            }
            contained.get_or_insert(600);
        }
    }
    if let Some(score) = contained {
        return Some(score);
    }
    letters_in_order(&t, &chars).map(|s| (100 + s).clamp(1, 599))
}

/// The best way to find the letters of `term` in order in `text`, scored like a typist
/// would expect: a letter at the start of a word or right after the previous one counts
/// more, and skipped letters cost a little. "wsl" in "why is my pc slow" takes the "s"
/// of "slow", not the one in "is". `None` if the letters are not all there.
fn letters_in_order(term: &[char], text: &[char]) -> Option<i32> {
    const NONE: i32 = i32::MIN / 4;
    // The work grows with the term times the text squared; titles are short, and letters
    // far into a long one are not worth finding.
    let text = &text[..text.len().min(160)];
    let term = &term[..term.len().min(64)];
    if term.is_empty() || term.len() > text.len() {
        return None;
    }
    let letter = |j: usize| 10 + if is_word_start(text, j) { 15 } else { 0 };
    // best[j]: the best score with the letters so far matched, the last one at `j`.
    let mut best: Vec<i32> = (0..text.len())
        .map(|j| {
            if text[j] == term[0] {
                letter(j) + if j == 0 { 10 } else { 0 }
            } else {
                NONE
            }
        })
        .collect();
    for &c in &term[1..] {
        let mut next = vec![NONE; text.len()];
        for j in 0..text.len() {
            if text[j] != c {
                continue;
            }
            let from = (0..j)
                .filter(|&k| best[k] > NONE)
                .map(|k| {
                    let step = if k + 1 == j {
                        10
                    } else {
                        -((j - k - 1).min(3) as i32)
                    };
                    best[k] + step
                })
                .max();
            if let Some(f) = from {
                next[j] = f + letter(j);
            }
        }
        best = next;
        // No way to go on: the rest of the term cannot match.
        if best.iter().all(|&s| s == NONE) {
            return None;
        }
    }
    best.into_iter().filter(|&s| s > NONE).max()
}

/// How well `query` matches a command, or `None`. Every word of the query must match the
/// title or the extra words; the title counts more.
pub fn score(query: &str, c: &Command) -> Option<i32> {
    let title = c.title.to_lowercase();
    let words = c.keywords.to_lowercase();
    let mut total = 0;
    for term in query.to_lowercase().split_whitespace() {
        let in_title = term_score(term, &title);
        let in_words = term_score(term, &words).map(|s| s - 400);
        total += in_title.into_iter().chain(in_words).max()?;
    }
    Some(total)
}

/// The commands to list for `query`, best first, as indices into `commands`. With nothing
/// typed: the suggested ones, in their order.
pub fn search(query: &str, commands: &[Command]) -> Vec<usize> {
    if query.trim().is_empty() {
        return commands
            .iter()
            .enumerate()
            .filter(|(_, c)| c.suggested)
            .map(|(i, _)| i)
            .take(MAX_RESULTS)
            .collect();
    }
    let mut hits: Vec<(i32, usize)> = commands
        .iter()
        .enumerate()
        .filter_map(|(i, c)| Some((score(query, c)?, i)))
        .collect();
    hits.sort_by(|a, b| {
        let (ca, cb) = (&commands[a.1], &commands[b.1]);
        b.0.cmp(&a.0)
            .then(ca.group.cmp(&cb.group))
            .then(cb.weight.total_cmp(&ca.weight))
            .then(a.1.cmp(&b.1))
    });
    hits.into_iter().take(MAX_RESULTS).map(|(_, i)| i).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use seismo_core::group::{Member, Section};
    use seismo_core::process::ProcessKey;

    fn app(id: &str, title: &str, image: &str, cpu: f64, processes: usize) -> AppGroup {
        AppGroup {
            id: id.into(),
            title: title.into(),
            subtitle: None,
            image_name: image.into(),
            members: (0..processes)
                .map(|i| Member {
                    key: ProcessKey {
                        pid: i as u32 + 10,
                        create_time: 1,
                    },
                    name: image.into(),
                    parent_pid: 0,
                    session_id: 1,
                    threads: 1,
                    handles: 1,
                    path: None,
                    cpu_percent: cpu,
                    memory: 1 << 20,
                    io_per_sec: 0.0,
                    gpu_percent: 0.0,
                })
                .collect(),
            cpu_percent: cpu,
            memory: (processes as u64) << 20,
            io_per_sec: 0.0,
            gpu_percent: 0.0,
            section: Section::Apps,
        }
    }

    fn sample_commands() -> Vec<Command> {
        let groups = vec![
            app("app:browser.exe", "Web Browser", "browser.exe", 12.0, 21),
            app("app:editor.exe", "Text Editor", "editor.exe", 3.0, 1),
            app("app:player.exe", "Music Player", "player.exe", 30.0, 2),
        ];
        let events = vec![EventItem {
            start: 5,
            metric: Metric::Cpu,
            label: "CPU 100% · Music Player at 11:44".into(),
        }];
        commands(&Context {
            groups: &groups,
            own_pid: 0,
            dark: false,
            graphs: true,
            alerts: false,
            spans: 3,
            events: &events,
        })
    }

    fn titles(cmds: &[Command], query: &str) -> Vec<String> {
        search(query, cmds)
            .into_iter()
            .map(|i| cmds[i].title.clone())
            .collect()
    }

    #[test]
    fn nothing_typed_lists_pages_and_the_busiest_apps() {
        let cmds = sample_commands();
        let t = titles(&cmds, "");
        assert_eq!(
            &t[..6],
            &[
                "Live view",
                "Rewind",
                "Startup",
                "Why is my PC slow?",
                "Alerts",
                "Settings"
            ]
        );
        assert_eq!(
            &t[6..],
            &[
                "Show Music Player (2)",
                "Show Web Browser (21)",
                "Show Text Editor"
            ]
        );
    }

    #[test]
    fn a_prefix_beats_a_word_start_beats_letters_apart() {
        let cmds = sample_commands();
        assert_eq!(titles(&cmds, "rew")[0], "Rewind");
        assert_eq!(titles(&cmds, "slow")[0], "Why is my PC slow?");
        // Letters in order: w, s, l.
        assert_eq!(titles(&cmds, "wsl")[0], "Why is my PC slow?");
        assert!(titles(&cmds, "zzz").is_empty());
    }

    #[test]
    fn every_word_must_match() {
        let cmds = sample_commands();
        let t = titles(&cmds, "end music");
        assert_eq!(t[0], "End Music Player (2)…");
        assert!(t.iter().all(|t| t.contains("Music")));
    }

    #[test]
    fn extra_words_find_commands_but_count_less() {
        let cmds = sample_commands();
        assert_eq!(titles(&cmds, "theme")[0], "Switch to the dark look");
        assert_eq!(
            titles(&cmds, "kill")[0],
            "End Music Player (2)…",
            "apps by CPU"
        );
        // Searching by exe name finds the app.
        assert_eq!(titles(&cmds, "editor.exe")[0], "Show Text Editor");
    }

    #[test]
    fn show_comes_before_end_and_busier_apps_first() {
        let cmds = sample_commands();
        let t = titles(&cmds, "player");
        assert_eq!(&t[..2], &["Show Music Player (2)", "End Music Player (2)…"]);
    }

    #[test]
    fn rewind_spans_and_spikes() {
        let cmds = sample_commands();
        let t = titles(&cmds, "rewind last");
        assert_eq!(
            &t[..3],
            &[
                "Rewind: the last hour",
                "Rewind: the last 6 hours",
                "Rewind: the last 24 hours"
            ]
        );
        assert!(
            titles(&cmds, "spike")
                .iter()
                .any(|t| t.contains("Music Player at 11:44"))
        );
    }

    #[test]
    fn toggles_say_what_they_will_do() {
        let cmds = commands(&Context {
            groups: &[],
            own_pid: 0,
            dark: true,
            graphs: false,
            alerts: true,
            spans: 5,
            events: &[],
        });
        let all: Vec<&str> = cmds.iter().map(|c| c.title.as_str()).collect();
        assert!(all.contains(&"Switch to the light look"));
        assert!(all.contains(&"Turn the graphs on"));
        assert!(all.contains(&"Turn alerts off"));
        assert!(all.contains(&"Rewind: the last 7 days"));
    }

    #[test]
    fn results_are_capped() {
        let groups: Vec<AppGroup> = (0..100)
            .map(|i| {
                app(
                    &format!("app:a{i}.exe"),
                    &format!("App {i}"),
                    &format!("a{i}.exe"),
                    1.0,
                    1,
                )
            })
            .collect();
        let cmds = commands(&Context {
            groups: &groups,
            own_pid: 0,
            dark: false,
            graphs: true,
            alerts: false,
            spans: 3,
            events: &[],
        });
        assert_eq!(search("app", &cmds).len(), MAX_RESULTS);
    }

    #[test]
    fn seismo_does_not_list_itself() {
        // Pid 10 is the first process of every test app; say it is Seismo's.
        let groups = vec![app("app:seismo.exe", "Seismo", "seismo.exe", 1.0, 1)];
        let cmds = commands(&Context {
            groups: &groups,
            own_pid: 10,
            dark: false,
            graphs: true,
            alerts: false,
            spans: 3,
            events: &[],
        });
        assert!(
            cmds.iter()
                .all(|c| !c.title.contains("Seismo") || c.group != Group::App)
        );
    }

    #[test]
    fn long_queries_end_early() {
        let long: String = "q".repeat(5_000);
        let started = std::time::Instant::now();
        assert_eq!(term_score(&long, "why is my pc slow?"), None);
        assert_eq!(term_score("zq", "abcdefghijklmnopqrstuvwxy z"), None);
        assert!(started.elapsed() < std::time::Duration::from_millis(50));
    }

    #[test]
    fn term_scores() {
        assert_eq!(term_score("why", "why is my pc slow?"), Some(1_000));
        assert_eq!(term_score("pc", "why is my pc slow?"), Some(800));
        assert_eq!(term_score("lo", "why is my pc slow?"), Some(600));
        assert!(term_score("wsl", "why is my pc slow?").unwrap() < 600);
        assert_eq!(term_score("x", "why"), None);
        // Accented letters and symbols do not panic.
        assert!(term_score("é", "café · ünïcode").is_some());
    }
}
