# Refined Windows

Glass pills on the Windows 11 taskbar for the numbers you check all day: GitHub activity, Codex and Claude usage limits, system usage and what is playing. Click a pill to open its panel.

It can also replace the Windows taskbar with its own: a centered dock with pinned apps and open windows, unread counts, live previews on hover, and tray icons, network, volume and the clock at the end. It follows light and dark mode, auto-hide and every monitor.

Native Rust, no WebView. Idle, it uses under 30 MB of memory and close to no CPU, and it gets out of the way while a fullscreen game runs.

Status: early development. Expect rough edges.

## Install

1. Download `refined-windows-<version>-x64.zip` from [Releases](https://github.com/chanuar/refined-windows/releases).
2. Unzip it to a folder that will stay put, for example `%LOCALAPPDATA%\Programs\Refined Windows`.
3. Run `refined-windows.exe`. It replaces the Windows taskbar with its own from the first start; turn off **Replace the Windows taskbar** in the settings to keep the one from Windows.

The executable is not signed yet, so Windows SmartScreen may warn the first time. Choose **More info**, then **Run anyway**.

It needs Windows 11 and no administrator rights.

## Use

- The taskbar and its panels can be read with Narrator and other screen readers.
- It follows the contrast themes of Windows, and its panels and alerts grow with the text size of Windows. The bar itself keeps its height.
- Click a pill to open its panel. `Ctrl+Alt+B` opens the panels from the keyboard: left and right move between them, ending with the tray icons, the connections, the sound, the notifications with the calendar and the settings. `Tab` or up and down move inside one, `Enter` or `Space` press, left and right move a slider, `Shift+F10` opens the menu of a tray icon and `Esc` closes.
- Usage alerts appear as a glass card above the clock. A copy stays in the Windows notification center.
- Click the clock for the notifications and the calendar. The wheel or the arrows change the month, and the calendar can be folded. Turn on **Count notifications next to the clock**, in the settings or in that panel, to read, open or delete your notifications, grouped by app, and to see how many there are. They are read from Windows, kept in memory only and never saved. Opening one opens its app: Windows does not tell other programs which conversation it came from, nor its buttons or pictures. `Win+N` still opens the panel of Windows.
- Right click a pill for settings: start with Windows, usage alerts at 80 %, the own taskbar, the language, which pills to show, the keyboard shortcut and **Quit Refined Windows**. No pill in sight? Open Refined Windows again and the settings appear.
- With the own taskbar, right click an app in the dock to open, pin, unpin or close it. Drag an app to reorder it: pinned apps keep their new order, open apps keep theirs until they close. Middle click opens a new window. Right click Start for the Windows tools menu.
- Click Start for the Start menu: pinned apps, all the installed ones, recent files and a search of apps and files. Just type to search, and right click an app to pin it, open its folder or uninstall it from Windows. The pinned apps are copied once from the Start menu of Windows and kept apart after that. File search asks the index of Windows, so it finds what Windows has indexed; the results come from your PC only, and what you type is not saved. **Recent files in the Start menu**, in the settings, hides the recent files. The Windows key still opens the Start menu of Windows.
- The arrow next to the clock lists the tray icons of your apps. Click one to open it, right click for its menu.
- Click the volume icon for the sound panel: the general volume, the output in use (click it to choose another) and the volume of each app that has sound open. The wheel over the icon changes the volume and a middle click mutes it. Windows has no documented way for an app to change the output, so that part uses an internal one; if a Windows update breaks it, the sound settings of Windows open instead.
- Click the network icon for the connections panel: Wi-Fi and Bluetooth on and off, the networks nearby, the paired devices and the brightness of the monitors that let programs change it. Windows only lists nearby networks to apps with location access; the list is read while it is on screen and is not saved. Paired headphones and speakers connect from the list; joining a network, pairing and the other Bluetooth devices open in Windows.

The app is in English and Spanish. It follows the language of Windows, and **Language** in the settings changes it. The clock follows the 12 or 24 hour format of Windows.

## Where the numbers come from

- **GitHub**: the GitHub API, with the token of the [GitHub CLI](https://cli.github.com) (`gh auth login`). The token stays in memory.
- **Codex**: the Codex CLI's own `codex app-server`, or its session files when that is not available.
- **Claude**: see below.
- **System and media**: Windows itself.

Refined Windows itself only talks to the GitHub API; the Codex and Claude tools use their own connections. Settings and a cache of the last readings are kept in `%LOCALAPPDATA%\Refined Windows`.

## Claude usage limits

The Claude pill shows the newest of two readings:

- Every 5 minutes, and every minute while the limits panel is open, Refined Windows runs Claude Code's own `/usage` command in the background. Claude Code answers it locally with its own sign-in; Refined Windows never reads your credentials. This works with the Claude Code CLI or with the Claude desktop app, which bundles Claude Code. It needs a Claude subscription: with an API key, `/usage` shows no limits.
- Run `refined-windows statusline install` once and the pill also updates each time Claude Code redraws its status line in a terminal. Any status line you already had keeps working: its output is shown as before. If you move the app folder, run the command again.

If a Claude Code version ever sends `/usage` to a model instead of answering it locally, Refined Windows notices it in the answer and stops asking until it restarts. That first question may count toward your usage.

## Uninstall

1. If you ran `refined-windows statusline install`, run `refined-windows statusline uninstall`.
2. Right click a pill, turn off **Start with Windows** and choose **Quit Refined Windows**.
3. Delete the app folder and `%LOCALAPPDATA%\Refined Windows`.
4. Optional: delete the copy of your old Claude Code settings, `%USERPROFILE%\.claude\settings.json.refined-windows-backup`, and the registry key that names the app in notifications, `HKEY_CURRENT_USER\Software\Classes\AppUserModelId\chanuar.RefinedWindows`.

If the Windows taskbar ever stays hidden after the app closes, run `refined-windows restore-taskbar`.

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
