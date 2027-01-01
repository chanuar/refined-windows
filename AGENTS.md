# Refined Windows

Native Windows 11 app in Rust. It draws glass pills (Claude Code sessions, GitHub, GitLab, Codex and Claude limits, system, media) over the taskbar band, with a panel per pill, and can replace the Windows taskbar with its own. More Windows improvements may follow as optional modules, so avoid baking "bar" into names. Status: early development.

## Checks before handoff

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo deny check
```

- One test: `cargo test -p refined-windows-core --locked fullscreen`. Package names are `refined-windows` (app) and `refined-windows-core`, `-net`, `-shell` and `-sources`.
- Ignored tests read or act on the real machine: notifications, tray icons, media, accounts. Run them one by one, on purpose.
- Never set `RUSTFLAGS` for a release build. It replaces the flags in `.cargo/config.toml` that link the C runtime, and the app would not start on a clean Windows.
- `CONTRIBUTING.md` explains `scripts/measure.ps1` (memory and CPU) and `scripts/hover-sheet.ps1` (how each part reacts to the mouse).

## Hard rule: test before pushing

Nothing is pushed, merged or opened as a pull request until it has been built and tested locally and shown to work:

1. All checks above pass on the exact commit being pushed.
2. The change was run for real: the app starts, and the affected pill, panel or behavior was exercised by hand on Windows 11. A green build alone is not enough.
3. The pull request says what was run and what was seen.

If something cannot be tested locally, do not push it; say what is missing. `main` is protected, so every change goes through a pull request.

## Crate boundaries

One executable, five crates. Keep these boundaries.

- `crates/core`: domain types and rules, no `windows` dependency.
- `crates/sources`: GitHub, GitLab, Codex and Claude: asks their tools and reads the answers. No UI.
- `crates/shell`: windows, composition, drawing, placement, visibility, hotkeys. No file or network I/O.
- `crates/net`: HTTPS over WinHTTP. The only crate besides `shell` and `app` allowed to use `unsafe`.
- `crates/app`: the binary. What it reads from Windows (sound, networks, notifications, media, tray icons, installed apps, file search), what each pill and panel draws, the settings and the subcommands.
- The UI thread never blocks on I/O.

## Code style

Full rules in `CONTRIBUTING.md`. The ones agents break most:

- Clear names and short functions instead of comments. Comment only what the code cannot say. No comments that restate the code, no commented-out code, no section banners.
- Every `unsafe` block needs a `// SAFETY:` comment. `unsafe` is forbidden in `core` and `sources`.
- No `unwrap`, `todo!` or `dbg!` outside tests. Lint exceptions use `#[expect(lint, reason = "...")]`, never `#[allow]`.
- Do not add dependencies or change `rust-toolchain.toml`, lint levels or `deny.toml` without saying why.

## Contracts: usage limits, GitHub and GitLab

- Codex limits come from `account/rateLimits/read` over `codex app-server` stdio, with session `.jsonl` files as fallback. Field names follow the installed Codex version; check `codex app-server generate-json-schema` when they change.
- Claude limits have two sources, and the view shows whichever reading is newest:
  - `statusLine` stdin JSON: `rate_limits.five_hour` and `rate_limits.seven_day`.
  - The text of `claude -p /usage --output-format json`: lines `Current session:` and `Current week (all models):`, with reset times in local time.
- `/usage` runs directly, without a shell, with `--tools "" --model haiku` as a second guard and `--strict-mcp-config` so it starts no MCP servers. If its JSON reports `num_turns` or `total_cost_usd` other than 0, the app stops polling `/usage` until restart.
- `/usage` starts a program of about 150 MB, so while the status line keeps the reading fresh it runs every 15 minutes instead of every 5. `codex app-server` waits the same way while the session files do. It starts with `-c features.plugins=false`, because with plugins every start runs `git` against their repository.
- When running `/usage` by hand in Git Bash, set `MSYS_NO_PATHCONV=1`. Otherwise it turns into a path and reaches the model as a prompt.
- Never read `credential_expires_at`.
- `statusline install` keeps one previous status line per folder of Claude Code. The previous command runs with `REFINED_WINDOWS_STATUSLINE` set so ours can never call itself.
- Timestamps from sources are Unix seconds, UTC. Convert to local time only for display. The GitHub query is the exception: GitHub counts contributions by calendar date, so it takes the local date.
- Saved GitHub data is shown only once `gh` says that the same account is still in use.
- GitLab is only asked through `glab api`, never with its token: its sessions renew with tokens that work once, so two programs renewing them would sign the user out. Never run `glab auth status --show-token` or read its configuration.
- What GitLab answers can belong to a company, so it stays in memory: never in the cache or a log.
- `glab` runs in the folder of Windows, because inside a repository it would pick the site of that repository. With several sites signed in, the one of a company goes before GitLab.com. While it does not answer, GitLab.com is shown and `glab auth status` is asked again with each reading. It is also asked when the site in use stops answering.
- The site of a company can be years old. The calendar and the pipelines are asked for apart, and what it refuses is left out: without `contributionCalendar` (GitLab 19.5) the events of a year are counted once and then only the new ones. Any other error of the calendar is taken as passing: it is asked for again with the next readings, three times at most, and then the events are counted. A reading in which the rest fails too does not count. Once a calendar has been read its days stay: while it is not renewed, the days from that one on are counted from the events. Events go by their id, because one can move to the next page while they are read.
- Each call to `glab` starts a program and takes a request from the site, so keep them few: after the first reading, two every 15 minutes, and three when there are new events (the calendar is only asked for again then, or on a new day). Opening the panel asks again only when its data is over a minute old. `glab` is not asked while the bar is covered.
- A branch fails when its newest pipeline failed, by number and not by date, because an older one can end later. Canceled and skipped ones do not count.
- A page of events can be shorter than asked for and not be the last one. Only an empty page, or one that reaches the events already read, ends the list.

## Contracts: Claude Code sessions

- The sessions tell what they do through hooks in the user settings of Claude Code. They are only installed when the user turns the setting on, after keeping a copy, and turning it off removes ours and nothing else. While they cannot be removed, `claude-hooks-left` stays in the data folder, the settings say it, and the next start with the setting off tries again. Test with another folder in `CLAUDE_CONFIG_DIR`, never with the real settings.
- A hook is the short `claude-hook` process. It writes one message to a named pipe of the bar and ends. Whatever goes wrong, it ends in silence and without an error, so Claude Code goes on as if it were not there. Only `PermissionRequest` waits, for the answer of the user. A `Reply` that is dropped without one ends the wait, and Claude asks as it always does.
- Each hook is its own process, so what they say can arrive in another order. A report older than the last one of its session only fills in its name, and a session that ended, also because its process did, only comes back when it starts again (`Sessions::hear`).
- Only the first line of the pipe asks for the name for itself (`FILE_FLAG_FIRST_PIPE_INSTANCE`). When it cannot have it, or a line fails, the listener tries again with longer pauses, up to a minute, and never ends until the setting is turned off. The one from before may still hold the name when the setting is turned off and on. The panel says that it cannot listen after five failures in a row.
- Claude Code starts a hook at every tool, also of subagents, so a hook has to cost very little. The libraries of Windows it does not use are loaded when something first calls them (`LOADED_WHEN_USED` in `crates/app/build.rs`), and the process of its session is found by going up from parent to parent (`ancestors::claude_above`), never by listing all that runs. With the bar open it takes about 6 ms and 17 million cycles, and 4 ms for a subagent. Measure again after adding a library or work to it.
- The bar never answers on its own, has no "allow all", and shows the whole command. It says when the command asks to leave the sandbox of Claude Code. A command that does not fit has no button to allow it. After an answer, the buttons of the next card ignore clicks for half a second.
- The first answer wins, in the bar or in Claude. When Claude is answered first it ends the hook, and the request leaves the queue.
- What the sessions say stays in memory: never in the cache or a log. `claude agents --json` tells the sessions that were already open, once, when the setting is turned on or the app starts. Never read `~/.claude/sessions`, `jobs` or `daemon`: they are not documented and hold keys.
- A session ends with the process that ran its hook (`ancestors.rs`). A simulated hook needs a parent that stays alive, or its session leaves at once. Runs of `claude -p` are left out.
- A session of the desktop app opens with its link, by the name the app gives it (`CLAUDE_CODE_HOST_SESSION_ID`) or by its id (`claude://resume?session=`), which goes to the session when the app already has it. Neither is documented. The sessions that were open before the bar do not tell where they are: when Claude Code was started by another `claude.exe`, that is the app.
- Closing a session of a terminal presses Ctrl+C in its console from the short `claude-close` process. A session of the desktop app or of an editor (`claude-vscode`, also in the editors made from VS Code) is only taken off the bar. So is one that goes on after Ctrl+C or whose console cannot be joined, as in a terminal run as administrator, and the panel says it.
- A new session opens with a link that writes its text without sending it, and the user sends it: `claude://code/new?folder=&q=` for the desktop app, not documented, and `claude-cli://open?cwd=&q=` for the terminal, documented. Never send it for them, and never answer the question about trusting a folder.
- The text of **Fix with Claude** says what failed, its link and the tool that reads its log, in the language of the bar. It carries no log. Names of workflows and branches can come from others, so they go in one short line without hidden marks.
- The folders where the user works with Claude are kept in `claude-folders.json`, 12 at most, and deleted when the setting is turned off. Each time it is turned on a new thread attends to them, which waits for the one from before to end (`Attendants`), because both use the same file. What arrives late from a session, or after its end, does not move them (`Sessions::is_news`), and the folder of a session that was already open goes after the ones known, because it may have started hours before. The folder of a repository is found by reading the `.git/config` of those folders, the ones inside them and the ones beside them. A repository goes by its site and its path, because the same path can be another repository in another site. A remote that uses a name from the SSH settings of the user only counts when a single folder has it, and a repository with two clones counts for none, so the user is asked and the answer is remembered while the app runs. **Fix with Claude** reads the `.git/config` of the folder it knows again before it opens it (`Job::Check`), and asks for another when it is gone or has another repository. One the user chose only has to be there. Opening a panel or doing something else with the tasks leaves it, and with a fullscreen window the question waits until the user leaves it. Which repository is in which folder stays in memory, because GitLab projects can belong to a company.
- The Windows folder dialog brings what other programs add to it, so it runs in the short `choose-folder` process.
- The mascots are original drawings in code (`crates/app/src/mascot`). Each frame is drawn once and a timer moves the strip (`reels.rs`), only while something moves in sight: with a fullscreen window, the display off or the animations off there is no timer. Three working mascots cost 0.3 % of one core. Measure again after touching it.

## Contracts: new versions

- The latest release is asked to the GitHub API without a token, at the start, every 6 hours and when the user presses the button. The app only opens the download page: it never downloads or installs a version.
- Each version is announced once. The last one announced is in the cache, so restarting the app does not repeat it.

## Contracts: text and access

- Every text the user reads or hears exists in Spanish and English: `Locale::pick` takes both, so a missing one does not compile. Dates, numbers and times go through `format`.
- Every hit area needs a spoken name: its own text, or a label when it only has an icon.
- What a list scrolls out of view keeps a hit area without height, so the keyboard and screen readers reach it and the list scrolls to it.

## Contracts: settings and the error log

- `settings.toml` keeps each setting on one line. The lines this version does not know are written back as they are, so an older version does not lose the settings of a newer one.
- `errors.log` is made to be pasted in public reports. It only takes the part that failed and a code or a kind of error: never what a service answered, what the user typed, or the name of an app, a network, a device, a file or an account. Go through `Loggable` for the errors of `sources` and `net`.
- A failure that repeats is written once, and again when it ends (`Incidents`). Services take their log from `main`, so tests never write to the real one. The UI thread uses `write_aside`.

## Contracts: visibility and motion

- Pills hide while a fullscreen window (exclusive or borderless) covers their monitor, stay visible otherwise, and never take keyboard focus.
- A pill whose content changes without changing its size is only drawn again where it is. The whole bar is laid out when a size changes, when Windows tells about a change, and every 10 seconds.
- In a panel, the light of the pointer is painted over the boxes behind a row and under its text (`Scene::highlight`), so a menu or a button with its own background lights up too. A scene that shows it in its own way (`Scene::lights_itself`), like the clipboard history, gets no light.
- Hidden pills draw nothing and sample nothing. Report memory and CPU numbers when a change could affect them.
- While the main bar is out of sight (a fullscreen window, autohide or the display off), what starts a program or asks another process waits longer: the limits, GitHub, GitLab, the tray icons and the unread counts. They catch up as soon as the bar is back. A program that is not installed is only looked for again after its long pause or when the user opens the panel.
- The previews of the dock are loose windows: one draws the titles and takes the pointer, and each picture has its own (`PictureWindow`), because Windows only rounds the corners of a thumbnail and gives it a shadow when it fills a window. They move in one `DeferWindowPos` for each frame of the screen, only while something moves.
- The preview is moved by springs (`core/src/spring.rs`), so it turns around from where it is when the pointer changes its mind. Do not replace them with animations of a fixed length.
- A panel grows out of the button that opens it and shrinks back towards it, so whoever opens one says where it comes from (`PanelWindow.source`). The panel from before fades under the new one instead of vanishing.
- A dock icon sinks while it is pressed (`Touch` in `core/src/tile.rs`) and hops while its app opens. The hops stop when the app shows a window, or after four.
- The dock slides when an app opens or closes. What moves hangs from the middle of its window, which never changes place, so a new width does not shake the icons. The window keeps the wider size until the icons that leave are gone (`PillWindow::settles_in`).
- Corners have three sizes, in `core/src/corners.rs`: panels, cards and rows. Pills and islands stay round.
- A few seconds after a panel closes, `SpareMemory` gives back what drawing it left behind. The drawing device runs on the processor, so its caches are memory of the app.
- An open panel never jumps. When its height changes or `Action::turn` gives a turn, what both scenes share at the top and at the bottom stays whole and the rest fades. Its window keeps the taller size until the panel has shrunk. Without the animations of Windows it changes at once.
- A long list glides: its rows are drawn once, with one view more on each side, and the compositor moves them (`PanelScroll`). Nothing is drawn per frame, so keep it that way.

## Contracts: Windows taskbar and tray

- The Windows taskbar always comes back, and it is only hidden once the band, the dock, the status group and the pills exist (`create_band`, `take_over`). The `guard` process shows it when the app ends or when its UI thread misses four probes in a row, and asks the app to hide it again once it answers.
- The guard calls `user32` before it says it is ready, so it never has to load a library to bring the taskbar back.
- The bar never waits for Explorer to hide or show the Windows taskbar: it asks with `ShowWindowAsync`, and Explorer does the last thing asked when it answers. Never mix it with `ShowWindow`, which does not keep that order. Only the guard and `restore-taskbar` wait, two seconds at most. What only Explorer knows, like a game in exclusive fullscreen or its auto-hide, is asked on a thread (`explorer_answers.rs`): both calls stop for seconds when Explorer does.
- The islands join while a window touches the bar, so the bar hears each window that moves. Windows also runs that hook each time the pointer moves, so there is none while a game covers the main screen in front (`follow_moving_windows`).
- The app marks its control window (user data 1) only while it replaces the taskbar; without the mark the guard does nothing.
- `launch-guard` starts the guard and ends, so ending the app's process tree does not reach it.
- Tray icons and unread counts are read from the hidden Windows taskbar with UI Automation, only while the own taskbar is shown. Only counts are drawn; an app that shows a mark without a number gets none.
- Icons that Windows keeps hidden only answer while their window is open, so it opens fully transparent. Every path that shows the Windows taskbar again also makes that window visible again.
- While the menu of a tray icon is open the tray panel stays, and no window of the bar is raised, because that would cover the menu.
- The dock keeps its own copies of the shortcuts of pinned apps in the data folder, because Windows deletes its own when an app is unpinned there or updated. A pin to a version that is no longer installed opens the installed one.

## Contracts: Start menu

- It opens from the button of the bar and with the Windows key, which is a registered shortcut (`RegisterHotKey`). Never use a keyboard hook, inject code into Explorer or hide the Start of Windows for it: this way Windows opens its own by itself when the app ends or does not answer.
- The Windows key only opens it when pressed on its own, so the shortcuts of Windows keep working. The key belongs to Windows while a fullscreen window covers the main bar, while the own taskbar or the setting is off, and with an administrator program in front. `Ctrl+Esc` always opens the Start of Windows.
- When its loader is not running, the button and the key open the one of Windows.
- What the user types and the files found are kept in memory only while it is open. The recent files stay in memory while their setting is on, so the menu opens complete. An icon goes with the path of its file, so it leaves with it, and one that arrives after that is not kept. None of it is written or logged.
- File search asks the index of Windows with letters and digits only, so the text cannot change the query.
- The clipboard is read on its own thread, because the program that copied the text may take any time to give it.
- Its pins are imported once, with `Export-StartLayout`, and never written to Windows.
- While a menu is open, a right click on another app opens that one and anything else outside it only closes it.
- Its power commands never force apps to close.

## Contracts: clipboard history

- The list is the one Windows keeps. It is read when the panel opens, on its own thread, and forgotten when the panel closes, except for what the user pins. Nothing copied is written or logged, and a test that uses the real clipboard never prints what is in it.
- Windows only gives the history to a thread with a single-threaded apartment. That thread lives as long as the panel, or until the chosen item is in the clipboard. The next panel has another one, so what was chosen goes to the clipboard in turns and only while nothing else has been chosen since (`Choices`). Each choice has 2 seconds from the click to the `Ctrl+V`, with every try in them, and after that nothing is written.
- `SetHistoryItemAsContent` answers before the clipboard changes and does nothing for the item that Windows put last. `Reader::put_back` deals with both, and pastes only when the clipboard holds the chosen item, which Windows marks with its id (`ClipboardHistoryItemId`). What the app writes itself carries a format of its own (`RefinedWindowsCopy`), looked for after closing the clipboard to know that it is still there. Before writing it waits while another program has the clipboard (`clipboard_frees_up`), and after any copy until no other program has it open (`is_free_to_paste`), and without that nothing is pasted: Windows looks at a new picture for some milliseconds, and a `Ctrl+V` in that time does nothing. The number Windows gives to what the clipboard has (`ClipboardVersion`) goes with the answer and is looked at again right before the `Ctrl+V`, so what another program copied meanwhile is not pasted. Do not write with `Clipboard::SetContent`: `Flush` never comes back without a message loop.
- `Ctrl+V` is only pressed once the program from before has the keyboard again and no modifier is held, within 2 seconds. With an administrator program Windows ignores it and the item stays copied. The program from before is only remembered from one panel to the next that takes its place, and opening a panel forgets a paste that still waits.
- Pasting without format leaves only the text, marked so that it does not enter the history again.
- With its shortcut it opens next to the text cursor, below the line or above it when it does not fit, and keeps that place until it closes. The user can drag it by any part of it that is not a control (`Held::Panel`): it follows the pointer to any screen, never leaves one, and its upper left corner stays where it was left, also from the list to the preview. The next time it opens next to the text cursor again. The program in front is asked on a thread of its own (`text_caret.rs`) and has 150 ms; then the panel opens next to the pointer. Programs made with Chromium are never asked through UI Automation, because that turns on their whole accessibility.
- What changes in a row under the pointer or the keyboard, like its cross, is a `Shape::Reacting`, so the shell draws it without asking for a new scene.
- **Delete all** asks first. Deleting one item does not.
- An app cannot pin an item in Windows nor tell which ones are pinned there. **Delete all** keeps those because Windows does.
- The pins of the panel are the app's own copies (`KeptCopy`), only in memory and gone when the app ends: 25 at most and 32 MB together, and the oldest ones leave first, once the new one has been read. One that takes more than that on its own is not pinned, and a picture of more than 40 million pixels is not read. While Windows still has the item, it is the one pasted. The copy is only used afterwards, marked so that it does not enter the history.
- The preview takes the place of the list in a window of its own, one fading under the other. A picture is read at full size only for it, and forgotten when it closes.

## Contracts: notifications

- Notifications from other apps are read only while the user turns the count on. They are kept in memory and never written or logged.
- The list is read again when the notification log of Windows changes size or date; its contents are never opened.
- The clock opens the panel with the calendar also when notifications are not read.
- Do not disturb is read and followed with `ToastNotificationManagerForUser`, which is documented. It is changed with `IQuietHoursSettings`, which is not, so only from the short `do-not-disturb` process. When Windows does not tell its state there is no button.

## Contracts: sound and connections

- The volume is read when Windows reports a change, never by polling. Only while the sound service of Windows does not answer is it opened again every 5 seconds. The volume of each app is read every second only while the sound panel is open.
- The output is changed with `IPolicyConfig`, an undocumented interface, only from the short `use-output` process, so a change in Windows cannot reach the bar. The device for calls only moves along when it was the same one, and a change that fails halfway is undone.
- Wi-Fi, Bluetooth and brightness are read on their own thread, once at start and then only while the connections panel is open.
- Nearby networks need the location permission of Windows, so they are only asked for while the Wi-Fi view is open, and their names are never written or logged.
- A new network is joined with a temporary profile, and Windows saves it only once it works, so a wrong password is never kept. The password lives in memory while its view is open, and it is never written or logged. Company networks (802.1X) open the settings of Windows.
- New Bluetooth devices are looked for only while their view is open. Pairing follows what the device asks for (nothing, a code to compare or a code to type) and never accepts a code on its own.
- Brightness goes over the cable of the monitor (DDC/CI) and takes tens of milliseconds, so never call it from the UI thread.
- Paired headphones and speakers connect and disconnect through the documented `KSPROPSETID_BtAudio` properties. Windows offers nothing for other Bluetooth devices, so those open its settings.

## Never

- Add code under a license incompatible with GPL-3.0-or-later.
- Copy code from Smooth or other taskbar projects. This project is written from scratch, even where licenses would allow reuse.
- Write tokens to disk, log them, or read Codex or Claude credential files.
- Commit real personal data: usage numbers, contribution data, paths with a user name, screenshots with private info. Fixtures are invented.
- Commit anything under `private/`.
- Require administrator rights or install drivers.
