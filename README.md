# Refined Windows

Glass pills on the Windows 11 taskbar for the numbers you check all day: GitHub activity, Codex and Claude usage limits, system usage and what is playing. Click a pill to open its panel.

Native Rust, no WebView. Target: under 20 MB of memory and no work at all while a fullscreen game runs.

Status: design phase. Nothing to install yet.

## Claude usage limits

Claude Code shares its usage limits only with its status line command. Run `refined-windows statusline install` once and the Claude pill updates each time Claude Code redraws its status line in a terminal. Any status line you already had keeps working: its output is shown as before.

The Claude desktop app does not run the status line (checked in December 2026), so sessions there leave the pill as it was.

## License

Copyright (C) 2026 chanuar

[GPL-3.0-or-later](LICENSE). You can use, change and share this app freely. If you distribute a modified version, you must share its source code under the same license.
