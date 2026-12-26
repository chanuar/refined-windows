# Refined Windows

Glass pills on the Windows 11 taskbar for the numbers you check all day: GitHub activity, Codex and Claude usage limits, system usage and what is playing. Click a pill to open its panel.

Native Rust, no WebView. Target: under 20 MB of memory and no work at all while a fullscreen game runs.

Status: design phase. Nothing to install yet.

## Claude usage limits

The Claude pill shows the newest of two readings:

- Every 5 minutes, and every minute while the limits panel is open, Refined Windows runs Claude Code's own `/usage` command in the background. Claude Code answers it locally with its own sign-in; Refined Windows never reads your credentials. This works with the Claude Code CLI or with the Claude desktop app, which bundles Claude Code. It needs a Claude subscription: with an API key, `/usage` shows no limits.
- Run `refined-windows statusline install` once and the pill also updates each time Claude Code redraws its status line in a terminal. Any status line you already had keeps working: its output is shown as before.

If a Claude Code version ever sends `/usage` to a model instead of answering it locally, Refined Windows stops asking until it restarts, so polling never spends your usage.

## License

Copyright (C) 2026 chanuar

[GPL-3.0-or-later](LICENSE). You can use, change and share this app freely. If you distribute a modified version, you must share its source code under the same license.
