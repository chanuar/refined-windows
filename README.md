<img src="crates/app/assets/logo.png" width="96" alt="">

# Refined Windows

A glass taskbar for Windows 11, with its own Start menu and the numbers you check all day: GitHub and GitLab activity, Codex and Claude usage limits, your Claude Code sessions, system usage and what is playing.

**[Download for Windows 11](https://github.com/chanuar/refined-windows/releases/latest)** · [Install](#install) · [What it does](#what-it-does) · [Keyboard](#keyboard) · [Privacy](#privacy)

<picture><source media="(prefers-color-scheme: dark)" srcset="assets/start-dark.webp"><img src="assets/start-light.webp" width="100%" alt="The Start menu shows the pinned apps and the recent files, lists all the apps, and finds two files while the word trip is typed"></picture>

Native Rust, no WebView, no administrator rights. Idle, it uses about 30 MB of memory and around 0.2% of one processor core, and it gets out of the way while a fullscreen game runs.

Status: early development. Expect rough edges. The images show the real app with sample data.

## Install

1. Download `refined-windows-<version>-x64.zip` from [Releases](https://github.com/chanuar/refined-windows/releases).
2. Unzip it to a folder that will stay put, for example `%LOCALAPPDATA%\Programs\Refined Windows`.
3. Run `refined-windows.exe`. It replaces the Windows taskbar with its own from the first start; turn off **Replace the Windows taskbar** in the settings to keep the one from Windows.

The executable is not signed yet, so Windows SmartScreen may warn the first time. Choose **More info**, then **Run anyway**.

It needs Windows 11 and no administrator rights.

## What it does

### Numbers on the taskbar

<picture><source media="(prefers-color-scheme: dark)" srcset="assets/pills-dark.webp"><img src="assets/pills-light.webp" width="100%" alt="The left end of the taskbar: 86 commits on GitHub and 124 contributions on GitLab in January, Codex at 38 percent, Claude at 56 percent, three Claude Code sessions as small flames with two of them working, processor, memory and graphics card temperature"></picture>

Click a pill to open its panel.

<picture><source media="(prefers-color-scheme: dark)" srcset="assets/github-dark.webp"><img src="assets/github-light.webp" width="100%" alt="GitHub panel with a year of contributions, pull requests waiting for review, open pull requests with their checks, a failed workflow run with a Fix button, the latest run and the repositories with the most commits"></picture>

<picture><source media="(prefers-color-scheme: dark)" srcset="assets/gitlab-dark.webp"><img src="assets/gitlab-light.webp" width="100%" alt="GitLab panel with a year of contributions, merge requests waiting for review, open merge requests with their pipelines, the failed pipelines and the projects with the most activity"></picture>

<picture><source media="(prefers-color-scheme: dark)" srcset="assets/limits-dark.webp"><img src="assets/limits-light.webp" width="400" alt="Usage limits panel with the five-hour and weekly windows of Codex and Claude Code, and when each one resets"></picture> <picture><source media="(prefers-color-scheme: dark)" srcset="assets/system-dark.webp"><img src="assets/system-light.webp" width="400" alt="System panel with processor, memory, graphics card temperature and video memory"></picture>

<picture><source media="(prefers-color-scheme: dark)" srcset="assets/media-dark.webp"><img src="assets/media-light.webp" width="400" alt="Media panel with the cover, the song, its progress and the playback buttons"></picture> <picture><source media="(prefers-color-scheme: dark)" srcset="assets/tray-dark.webp"><img src="assets/tray-light.webp" width="400" alt="List of the tray icons of the open apps"></picture>

- Usage alerts appear at 80%, and again at 92%, as a glass card above the clock. A copy stays in the Windows notification center.
- Right click a pill for the settings: start with Windows, usage alerts, the own taskbar, the language, which pills to show, the keyboard shortcuts and **Quit Refined Windows**. No pill in sight? Open Refined Windows again and the settings appear.

### Claude Code sessions

Turn on **Claude Code sessions in the bar** in the settings, and each session you have open in a terminal or in the Claude desktop app gets a mascot in the bar.

<picture><source media="(prefers-color-scheme: dark)" srcset="assets/claude-question-dark.webp"><img src="assets/claude-question-light.webp" width="400" alt="Over the bar, a card with a purple flame asks where the theme switch should go, with three answers to choose from"></picture> <picture><source media="(prefers-color-scheme: dark)" srcset="assets/claude-sessions-dark.webp"><img src="assets/claude-sessions-light.webp" width="400" alt="List of the Claude Code sessions: two working, one waiting for a message, and a row to start a new task"></picture>

- When Claude asks a question or wants to run a command, a card opens over the bar and you answer there. With several waiting, one shows at a time and the rest wait their turn. You can also put the card away or answer in Claude, as always.
- When a session finishes, a card shows the beginning of its answer for a few seconds. When the limit runs out, the bar says when it is back.
- Click the mascots for the list of sessions: open one, close one of a terminal, or take one of the app off the bar.
- `Win+Alt+C`, or **New task for Claude** in that list, starts a session: write what it should do and choose the folder. It opens in the Claude app or in the terminal with the text written, and you send it.
- **Fix**, next to each failed run in the GitHub and GitLab panels, starts a session in the folder of that repository with what failed and its link. If the folder is not found, it asks you once.
- The options of that list change the mascot and its color, and turn off the animations, the cards or the mascots.

<picture><source media="(prefers-color-scheme: dark)" srcset="assets/claude-task-dark.webp"><img src="assets/claude-task-light.webp" width="400" alt="New task panel with a text box, the last folders used and a choice between the app and the terminal"></picture> <picture><source media="(prefers-color-scheme: dark)" srcset="assets/claude-options-dark.webp"><img src="assets/claude-options-light.webp" width="400" alt="Options with four mascots (a flame, a cat, a fox and a ghost), their colors, and switches for the mascots, the animations and the cards"></picture>

While the mascots move, the app uses about 0.4% of one processor core. They stop while a fullscreen window covers the bar.

It needs Claude Code 2.1.139 or newer. Sessions in the cloud or on another computer do not appear.

### A taskbar of its own

<picture><source media="(prefers-color-scheme: dark)" srcset="assets/window-preview-dark.webp"><img src="assets/window-preview-light.webp" width="100%" alt="A click on the calculator in the dock shows its three open windows to choose one"></picture>

<picture><source media="(prefers-color-scheme: dark)" srcset="assets/sound-dark.webp"><img src="assets/sound-light.webp" width="400" alt="The sound panel unfolds the list of outputs, changes to the headphones and back to the speakers"></picture> <picture><source media="(prefers-color-scheme: dark)" srcset="assets/connections-dark.webp"><img src="assets/connections-light.webp" width="400" alt="The connections panel opens the list of Wi-Fi networks, goes back and opens the list of Bluetooth devices"></picture>

It replaces the Windows taskbar with a centered dock of pinned apps and open windows, on every monitor. It follows light and dark mode and auto-hide. With **Islands when no window touches the bar**, in the settings, the bar splits into separate pills over a free desktop.

- **Dock**: unread counts, live previews on hover, and a second mark under an app with several windows. A click on an app with several windows shows them to choose one. Right click an app to open, pin, unpin or close it, and drag it to reorder: pinned apps keep their new order, open apps keep theirs until they close. Middle click opens a new window. Right click Start for the Windows tools menu, and an empty part of the bar for the clipboard history, the Task Manager and the settings.
- **Tray icons**: the arrow next to the clock lists them. Click one to open it, right click for its menu.
- **Sound**: the general volume, the output in use (click it to choose another) and the volume of each app that has sound open. The wheel over the icon changes the volume and a middle click mutes it. Windows has no documented way for an app to change the output, so that part uses an internal one; if a Windows update breaks it, the sound settings of Windows open instead.
- **Connections**: Wi-Fi and Bluetooth on and off, the networks nearby, the paired devices and the brightness of the monitors that let programs change it. Choose a network to join it, with its password if it needs one, or **Add a device** to pair a Bluetooth one. Paired headphones and speakers connect from the list; company networks and the other Bluetooth devices open in Windows.

### Start menu, notifications and calendar

<picture><source media="(prefers-color-scheme: dark)" srcset="assets/notifications-dark.webp"><img src="assets/notifications-light.webp" width="400" alt="Notifications grouped by app, with a button for do not disturb, above a calendar of the month"></picture> <picture><source media="(prefers-color-scheme: dark)" srcset="assets/settings-dark.webp"><img src="assets/settings-light.webp" width="400" alt="Settings panel with a switch for each option and for each pill"></picture>

- **Start**: opens with the Windows key or its button. It has the pinned apps, all the installed ones, recent files and a search of apps and files. Just type to search, and right click an app to pin it, open its folder or uninstall it from Windows. Drag a pinned app to move it. The pinned apps are copied once from the Start menu of Windows and kept apart after that. `Ctrl+Esc` still opens the Start menu of Windows, and a switch in the settings gives it the Windows key back.
- **Clock**: click it for the notifications and the calendar. The wheel or the arrows change the month, and a click on the date folds the calendar. The moon turns do not disturb of Windows on and off. Turn on **Count notifications next to the clock**, in the settings or in that panel, to read, open or delete your notifications, grouped by app, and to see how many there are. Opening one opens its app: Windows does not tell other programs which conversation it came from, nor its buttons or pictures. `Win+N` still opens the panel of Windows.
- **Clipboard history**: `Win+Alt+V` shows the texts and pictures you copied last, next to the text cursor, or next to the mouse in the apps that do not tell where their cursor is. Drag it by its title if it is in the way. Type to search the texts, and press `Enter` or click one to paste it in the app you were using. `Shift+Enter` pastes it without format, and the cross deletes it. The views show everything, only pictures, only links or what you pinned. Pin what you are going to paste many times: it stays until the app closes, even when Windows no longer has it, up to 25 items and 32 MB. `Space` shows the selected item in large, to read a long text or see a picture before pasting it. Right click an item for the same options. The list is the one Windows keeps: up to 25 items, emptied when the PC restarts except for the ones pinned in `Win+V`, which still opens the one of Windows. In an app that runs as administrator the item stays copied and you paste it with `Ctrl+V`.

<picture><source media="(prefers-color-scheme: dark)" srcset="assets/clipboard-dark.webp"><img src="assets/clipboard-light.webp" width="100%" alt="The clipboard history: a picture is pinned and shown in large, and then the views show only the pictures, only the links and the pinned items"></picture>

When Windows has an update waiting, the power menu does not offer to update and shut down. Press `Ctrl+Esc` and use the Start menu of Windows for that.

## Keyboard

| Key | What it does |
| --- | --- |
| `Win` | Opens and closes the Start menu. The shortcuts of Windows, such as `Win+R`, stay the same. |
| `Ctrl+Alt+B` | Opens the first panel from anywhere. You can change it in the settings. |
| `Win+Alt+V` | Opens the clipboard history. You can change it in the settings. |
| `Left` `Right` | Move between panels: the pills, the tray icons, the connections, the sound, the notifications with the calendar and the settings. On a slider, change its value. |
| `Tab` `Up` `Down` | Move inside a panel |
| `Enter` `Space` | Press |
| `Shift+F10` | Opens the menu of a tray icon or of an app in the Start menu |
| `Alt+Shift+arrows` | Move the selected pinned app of the Start menu |
| `Shift+Enter` | Pastes the selected item of the clipboard history without format |
| `Space` | Shows the selected item of the clipboard history in large, and goes back to the list. While you search, it writes a space. |
| `Ctrl+Tab` | Goes to the next view of the clipboard history, and `Ctrl+Shift+Tab` to the previous one |
| `Ctrl+P` | Pins or unpins the selected item of the clipboard history |
| `Esc` | Closes the panel |

The taskbar and its panels can be read with Narrator and other screen readers. They follow the contrast themes of Windows, and the panels and alerts grow with its text size. The bar itself keeps its height.

The app is in English and Spanish. It follows the language of Windows, and **Language** in the settings changes it. The clock follows the 12 or 24 hour format of Windows.

## Where the numbers come from

- **GitHub**: the GitHub API, with the token of the [GitHub CLI](https://cli.github.com) (`gh auth login`). The token stays in memory.
- **GitLab**: what the [GitLab CLI](https://docs.gitlab.com/cli/) answers, on GitLab.com or on the site of a company (`glab auth login`). Without it the pill does not appear. The app never sees the token, and these numbers stay in memory.
- **Codex**: the Codex CLI's own `codex app-server`, or its session files when that is not available.
- **Claude**: see below.
- **System and media**: Windows itself.

Refined Windows itself only talks to the GitHub API; the GitLab, Codex and Claude tools use their own connections. Settings and a cache of the last readings, without those of GitLab, are kept in `%LOCALAPPDATA%\Refined Windows`.

## Privacy

What the panels show stays on your PC:

- **Notifications** are read from Windows, kept in memory only and never saved.
- **Clipboard history** is read from Windows while its panel is open and forgotten when it closes. What you pin in it stays in memory until the app closes. None of it is ever saved. What a password manager marks as private is not in it, but a password copied from a note is, as in the panel of Windows.
- **Search** asks the index of Windows, so it finds what Windows has indexed. The results come from your PC only, and what you type is not saved. To hide the recent files, turn off **Recent files in the Start menu** in the settings.
- **Nearby networks** are listed by Windows only to apps with location access. The list is read while it is on screen and is not saved. The password of a network goes to Windows, which saves it only if the network accepts it.
- **Claude Code sessions** tell the bar what they do through [hooks](https://code.claude.com/docs/en/hooks), which are added to the settings of Claude Code when you turn the option on. A copy of those settings is kept first, and turning it off removes only these hooks. What the sessions say stays in memory. The last folders you used with Claude are kept in `claude-folders.json`, in `%LOCALAPPDATA%\Refined Windows`, until you turn it off. Refined Windows never answers for you: without your click, Claude asks as always.
- **New versions** are looked for in the releases of this repository when the app starts and every 6 hours. The request goes to GitHub without your account and says only which version you have. The app tells you once and never installs anything by itself. To stop it, turn off **Tell me when there is a new version** in the settings; **Check now** still works.
- **Errors** are written to `errors.log`, in `%LOCALAPPDATA%\Refined Windows`: when it happened, which part failed and the error code. It holds no answers from GitHub, GitLab, Codex or Claude, nothing you type and no names of networks, devices or files. The app never sends it.

## Claude usage limits

The Claude pill shows the newest of two readings:

- Every 5 minutes, and every minute while the limits panel is open, Refined Windows runs Claude Code's own `/usage` command in the background. Claude Code answers it locally with its own sign-in; Refined Windows never reads your credentials. While the status line below keeps the numbers fresh, it asks every 15 minutes instead, and it asks less often while the bar is out of sight. This works with the Claude Code CLI or with the Claude desktop app, which bundles Claude Code. It needs a Claude subscription: with an API key, `/usage` shows no limits.
- Open a terminal in the app folder and run `.\refined-windows.exe statusline install` once, and the pill also updates each time Claude Code redraws its status line in a terminal. Any status line you already had keeps working: its output is shown as before. If you move the app folder, run the command again.

If a Claude Code version ever sends `/usage` to a model instead of answering it locally, Refined Windows notices it in the answer and stops asking until it restarts. That first question may count toward your usage.

## Uninstall

1. If you installed the status line, open a terminal in the app folder and run `.\refined-windows.exe statusline uninstall`.
2. Right click a pill, turn off **Claude Code sessions in the bar** and **Start with Windows**, and choose **Quit Refined Windows**.
3. Delete the app folder and `%LOCALAPPDATA%\Refined Windows`.
4. Optional: delete the copies of your old Claude Code settings, `settings.json.refined-windows-backup` and `settings.json.refined-windows-hooks-backup` in `%USERPROFILE%\.claude`, and the registry key that names the app in notifications, `HKEY_CURRENT_USER\Software\Classes\AppUserModelId\chanuar.RefinedWindows`.

If the Windows taskbar ever stays hidden after the app closes, open a terminal in the app folder and run `.\refined-windows.exe restore-taskbar`.

## Build from source

Install Rust with [rustup](https://rustup.rs); the toolchain version is pinned in `rust-toolchain.toml`. Then:

```sh
cargo build --release
```

The executable is `target/release/refined-windows.exe`. See [CONTRIBUTING.md](CONTRIBUTING.md) before sending changes.

## License

Copyright (C) 2026 chanuar

[GPL-3.0-or-later](LICENSE). You can use, change and share this app freely. If you distribute a modified version, you must share its source code under the same license.

The download includes the licenses of the libraries inside the app, in `THIRD-PARTY-NOTICES.txt` and `RUST-LIBRARY-NOTICES.html`.
