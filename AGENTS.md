# Refined Windows

Native Windows 11 app in Rust that draws glass pills (GitHub, Codex and Claude limits, system, media) over the taskbar band, with a panel per pill. More Windows improvements may follow as optional modules, so avoid baking "bar" into names. Status: early development.

## Where code will belong

Cargo workspace, one executable:

- `crates/core`: domain types and rules, no `windows` dependency.
- `crates/sources`: one module per data source, no UI.
- `crates/shell`: windows, composition, drawing, placement, visibility, hotkeys. No file or network I/O.
- `crates/net`: HTTPS over WinHTTP. The only crate besides `shell` and `app` allowed to use `unsafe`.
- `crates/app`: binary, settings, single instance, `statusline` subcommand.

Keep these boundaries. The UI thread never blocks on I/O.

## Code style

Full rules in `CONTRIBUTING.md`. The ones agents break most:

- Self-explanatory code: clear names and short functions instead of comments. Comment only what the code cannot say. No comments that restate the code, no commented-out code, no section banners.
- Every `unsafe` block needs a `// SAFETY:` comment. `unsafe` is forbidden in `core` and `sources`.
- No `unwrap`, `todo!`, `dbg!` outside tests. Lint exceptions use `#[expect(lint, reason = "...")]`, never `#[allow]`.
- Do not add dependencies or change `rust-toolchain.toml`, lint levels or `deny.toml` without saying why.

## Contracts

- Codex limits: `account/rateLimits/read` over `codex app-server` stdio; session `.jsonl` files as fallback. Field names follow the installed Codex version, check `codex app-server generate-json-schema` when they change.
- Claude limits: `statusLine` stdin JSON, `rate_limits.five_hour` and `rate_limits.seven_day`; and the text of `claude -p /usage --output-format json` (lines `Current session:` and `Current week (all models):`, reset times in local time), run directly without a shell, with `--tools "" --model haiku` as a second guard and `--strict-mcp-config` so it starts no MCP servers. If its JSON reports `num_turns` or `total_cost_usd` other than 0, the app stops polling `/usage` until restart. Never read `credential_expires_at`. The view shows whichever reading is newest.
- Timestamps from sources are Unix seconds, UTC. Convert to local time only for display. The GitHub query is the exception: GitHub counts contributions by calendar date, so it takes the local date. Saved GitHub data is shown only once `gh` says that the same account is still in use.
- Every text the user reads or hears exists in Spanish and English: `Locale::pick` takes both, so a missing one does not compile. Dates, numbers and times go through `format`.
- Every hit area needs a spoken name: its own text, or a label when it only has an icon.
- Pills hide while a fullscreen window (exclusive or borderless) covers their monitor, stay visible otherwise, and never take keyboard focus.
- Notifications from other apps are read only while the user turns the count on, are kept in memory and are never written or logged. The list is read again when the notification log of Windows changes size or date; its contents are never opened. The clock opens the panel with the calendar also when they are not read.
- The Start menu opens only from the button of the bar; the Windows key is never intercepted. When its loader is not running, the button opens the one of Windows. What the user types and the files found are kept in memory only while it is open. The recent files stay in memory while their setting is on, so the menu opens complete. None of it is written or logged. File search asks the index of Windows with letters and digits only, so the text cannot change the query. Its pins are imported once, with `Export-StartLayout`, and never written to Windows.
- The power commands of the Start menu never force apps to close.
- What a list scrolls out of view keeps a hit area without height, so the keyboard and screen readers reach it and the list scrolls to it.
- An open panel never jumps: when its height changes or `Action::turn` gives a turn, what both scenes share at the top and at the bottom stays whole and the rest fades. Its window keeps the taller size until the panel has shrunk. Without the animations of Windows it changes at once.
- Tray icons and unread counts are read from the hidden Windows taskbar with UI Automation, only while the own taskbar is shown. Only counts are drawn; an app that shows a mark without a number gets none. Icons that Windows keeps hidden only answer while their window is open, so it opens fully transparent; every path that shows the Windows taskbar again also makes that window visible again. While the menu of a tray icon is open the tray panel stays, and no window of the bar is raised, because that would cover the menu.
- The Windows taskbar always comes back. The `guard` process shows it when the app ends or when its UI thread misses four probes in a row, and asks the app to hide it again once it answers. The app marks its control window (user data 1) only while it replaces the taskbar; without the mark the guard does nothing. `launch-guard` starts the guard and ends, so ending the app's process tree does not reach it.
- The volume is read when Windows reports a change, never by polling; only while the sound service of Windows does not answer is it opened again every 5 seconds. The volume of each app is read every second only while the sound panel is open. The output is changed with `IPolicyConfig`, an undocumented interface, only from the short `use-output` process, so a change in Windows cannot reach the bar. The device for calls only moves along when it was the same one, and a change that fails halfway is undone.
- Wi-Fi, Bluetooth and brightness are read on their own thread, once at start and then only while the connections panel is open. Nearby networks need the location permission of Windows, so they are only asked for while the Wi-Fi view is open, and their names are never written or logged. Brightness goes over the cable of the monitor (DDC/CI) and takes tens of milliseconds, so never call it from the UI thread. Paired headphones and speakers connect and disconnect through the documented `KSPROPSETID_BtAudio` properties; Windows offers nothing for other Bluetooth devices, so those open its settings.
- The dock keeps its own copies of the shortcuts of pinned apps in the data folder, because Windows deletes its own when an app is unpinned there or updated. A pin to a version that is no longer installed opens the installed one.
- `statusline install` keeps one previous status line per folder of Claude Code, and the previous command runs with `REFINED_WINDOWS_STATUSLINE` set so ours can never call itself.
- While the main bar is out of sight (a fullscreen window or autohide), what starts a program or asks another process waits longer: the limits, the tray icons and the unread counts. They catch up as soon as the bar is back.
- Hidden pills draw nothing and sample nothing. Report memory and CPU numbers when a change could affect them.

## Hard rule: test before pushing

Nothing is pushed, merged or opened as a pull request until it has been built and tested locally and shown to work:

1. All checks below pass on the exact commit being pushed.
2. The change was run for real: the app starts, and the affected pill, panel or behavior was exercised by hand on Windows 11. A green build alone is not enough.
3. The pull request says what was run and what was seen.

If something cannot be tested locally, do not push it; say what is missing.

## Never

- Add code under a license incompatible with GPL-3.0-or-later.
- Copy code from Smooth or other taskbar projects. This project is written from scratch, even where licenses would allow reuse.
- Write tokens to disk, log them, or read Codex or Claude credential files.
- Commit real personal data: usage numbers, contribution data, paths with a user name, screenshots with private info. Fixtures are invented.
- Commit anything under `private/`.
- Require administrator rights or install drivers.

## Checks before handoff

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo deny check
```
