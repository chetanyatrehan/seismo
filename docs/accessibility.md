# Accessibility

What Seismo supports, and how each part was checked (December 2026, milestone M6).

## Windows settings Seismo follows

| Setting | What Seismo does |
| --- | --- |
| **Display scale** (100% to 200%) | Everything is drawn at the monitor's scale, sharp at any size. The first window opens centred above the taskbar and smaller if needed, so it fits on a 1080p screen at 175%. In a narrow window, the Startup table makes two columns narrower so its buttons stay in view. |
| **Contrast themes** (high contrast) | While one is on, every colour comes from the theme the user chose: window, text, grey text, highlight. Selections are drawn as a highlight border, so text keeps its own colour; the heat colours behind busy numbers are left out, and the numbers stay. A change applies within a second. |
| **Animation effects** | When they are off, nothing moves: the switches change at once. |
| **App theme** (light or dark) | With the System look, Seismo follows a change at once. The standard widgets (scroll bars, menus) follow Seismo's look, also when it differs from Windows'. |

## Keyboard

Everything can be done with the keyboard.

| Keys | Where | What they do |
| --- | --- | --- |
| Ctrl+K | Anywhere | The command palette: every page, every app, Rewind spans and spikes, settings |
| 1 to 4 | Anywhere, except while typing in the filter | Live, Rewind, Startup, Why slow? |
| / | Anywhere | Filter the live view |
| Up, Down | Live view | Move the selection |
| Enter, Del, Shift+Del | Live view | Details, end the app, end it with its child processes (each asks first) |
| Left, Right (Shift for more), [ and ], Esc | Rewind | Move through the recording, jump between spikes, back to live |
| Tab, Shift+Tab | Settings, Alerts, dialogs | Move between switches, choices and buttons; each shows a focus ring or a thicker border |
| Space, Enter | Switches and buttons | Toggle or press |
| Left, Right, Home, End | Choices (for example the theme) | Choose |

A confirmation dialog puts the focus on Cancel, the safe choice, also when it opens from the command palette.

## Screen readers

Seismo's UI library, Slint, exposes the window through Windows UI Automation, which Narrator and NVDA read. Every button, switch, choice, filter box and list row has a name; list rows say the app, its process count, CPU, memory and GPU (for example "Example Browser, 12 processes, CPU 8.0%, memory 1,900 MB, GPU 10.9%"). Each check on "Why is my PC slow?" is one line with its result ("CPU: 16% over the last 30 seconds, fine"). Decorative icons are hidden.

## How this was checked

- The UI Automation tree of each page was listed with a script (control type, name, focusable) and no control without a name was found.
- Screenshots at 125%, 150% and 175% display scale, and of each page with a dark and a light contrast theme (`SEISMO_CONTRAST=dark` or `light` imitates one with the colours of Windows 11's Aquatic and Desert themes, without changing Windows' settings).
- Tab and arrow-key presses sent to Seismo's own window, with the settings written to a test folder.

Not checked yet: a full session with Narrator or NVDA by a screen reader user. Reports are welcome as issues.
