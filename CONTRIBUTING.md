# Contributing

Thanks for your interest. The project is in an early stage and its direction is decided by the maintainer, so please open an issue before writing a large change.

## Bugs

Open an issue with the bug report form. Include your Windows version (run `winver`), your monitors and their scale, and your taskbar settings. Most bugs depend on them.

## Ideas

Open an issue with the feature request form. Explain the problem first, then the idea. Not every idea will fit: the app aims to stay small and to do nothing while you are not looking at it.

## Pull requests

Every pull request must be built and tested locally before it is opened: all checks pass, and the change was run on Windows 11 and seen working. Untested pull requests are closed.

- Keep each pull request to one change.
- Run the checks below and make sure they pass.
- Follow the code style below.
- Use [Conventional Commits](https://www.conventionalcommits.org/) in English, for example `fix(shell): keep pills above the taskbar after Explorer restarts`.
- Do not include real personal data in tests or screenshots: usage numbers, tokens, file paths with a user name.
- Changes to how the pills hide or show need a description of how you tested them by hand.

## Code style

The tools enforce most of it, and CI fails on any warning.

- **Formatting:** `rustfmt` with the settings in `rustfmt.toml`. Do not format by hand.
- **Lints:** Clippy with the `pedantic` group, configured in the root `Cargo.toml`. To silence a lint in one place, use `#[expect(lint, reason = "...")]`; `#[allow]` is rejected.
- **No panics in app code:** no `unwrap`, `todo!` or `dbg!`. Return errors instead. Tests may unwrap.
- **Errors:** `net` and `sources` have error enums that implement `std::error::Error`. What the user reads about them, what failed and what to do, is in `crates/app/src/failure.rs`.
- **Unsafe:** only in `crates/shell`, `crates/net` and `crates/app`, where Windows APIs need it. `core` and `sources` forbid it. Every `unsafe` block has a `// SAFETY:` comment saying why it is sound; this is the one kind of comment that is always required.
- **Comments:** otherwise, write self-explanatory code with clear names and short functions. Comment only what the code cannot say.
- **Boundaries:** `core` has no Windows code, `sources` has no UI, `shell` does no file or network I/O.
- **Dependencies:** as few as possible, each one justified in its pull request. They must pass `cargo deny check` (licenses compatible with GPL-3.0, no known vulnerabilities, crates.io only). `Cargo.lock` is committed.
- **Toolchain:** the Rust version is pinned in `rust-toolchain.toml` and only changes in its own pull request.

## Checks

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo deny check
```

`cargo deny` is installed with `cargo install --locked cargo-deny`.

To report memory, GPU memory, CPU and context switches of the running app, run `powershell -ExecutionPolicy Bypass -File scripts\measure.ps1` (averages over 300 s; pass `-Seconds 60` for a shorter run).

After changing how anything on the bar looks or reacts, run `powershell -ExecutionPolicy Bypass -File scripts\hover-sheet.ps1 -Path hovers.png` with the continuous bar and with the islands. It moves the mouse over every part, saves a sheet with each one before, during and after the hover, and names the ones that do not react or stay lit. The sheet shows your screen: do not attach it to a pull request.

The icon is drawn in `crates/app/assets/icon`. `16`, `20`, `24` and `32` have fewer details and sit on whole pixels; `large` is for every size above. After changing one, export them to `app.ico` (16, 20, 24, 32, 40, 48, 64, 128 and 256) and `large` to `logo.png` (256), which the notifications use.

By contributing, you agree that your contribution is licensed under the [GNU General Public License v3.0 or later](LICENSE).
