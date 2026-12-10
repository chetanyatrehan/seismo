# 0005: The command palette, and no developer tools

**Status:** accepted
**Date:** 2026-12-10

## Scope change: no Ports and Services pages

The plan for M5 had two developer tools: which process listens on which port, and starting and stopping services. They are dropped:

- Windows Task Manager already has a Services tab that starts and stops services.
- Listening ports are a developer's question, answered by Resource Monitor and `netstat`; most people never need them.
- Seismo's aim is to stay small and focused on what Task Manager does not do: history (Rewind), a real startup timeline, plain answers ("Why is my PC slow?") and alerts.

The Ports and Services pages are removed from the sidebar, with their placeholder pages and keys.

## The command palette

**Ctrl+K** opens a search box over the window, from any page, also while typing in the filter box. Typing narrows a list of commands; the arrow keys pick one and Enter runs it. Esc, or a click outside, closes it. Everything can also be done with the mouse.

### Commands

| Group | Commands |
| --- | --- |
| Go to | Live view (1), Rewind (2), Startup (3), Why is my PC slow? (4), Alerts, Settings |
| Apps | For every running app except Seismo itself: "Show *app*" (selects it in the live view) and "End *app*…" (opens the usual end-task confirmation, which refuses protected processes) |
| Rewind | Show the last hour, 6 hours or 24 hours (3 and 7 days when kept), and each spike of the last 24 hours |
| Settings | Dark or light look, graphs on or off, alerts on or off |
| Seismo | Refresh the startup list, Delete history… (with its confirmation), Quit Seismo |

Nothing in the palette changes the PC without the confirmation the same action has elsewhere.

### Matching

Pure rules in `palette.rs`, tested without the UI:

- Each command has a title and extra words people may type (for example "theme" for the dark look, "slow", "problem" for the Why page).
- A query matches when its characters appear in order (so "wsl" finds "**W**hy is my PC **sl**ow"); spaces separate words that must all match. Of all the ways the letters can be found, the best one counts: letters at the start of a word, or next to each other, count more.
- The best matches come first: the whole title starting with the query, then a word starting with it, then letters next to each other, then letters apart. Ties keep the groups' order, and apps by their CPU use.
- With no query, the palette shows the pages, the main actions and the five busiest apps.
- At most 50 results are listed.

## Consequences

- The palette reads the live view's apps when it opens; the list does not change while it is open.
- Keys: Ctrl+K anywhere (again to close); in the palette Up, Down, Page Up, Page Down, Enter and Esc. Home and End stay with the search box, where they move the cursor.
