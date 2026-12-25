# Contributing

Thanks for your interest. The project is in an early stage and its direction is decided by the maintainer, so please open an issue before writing a large change.

## Bugs

Open an issue with the bug report form. Include your Windows version (run `winver`), your monitors and their scale, and your taskbar settings. Most bugs depend on them.

## Ideas

Open an issue with the feature request form. Explain the problem first, then the idea. Not every idea will fit: the app aims to stay small and to do nothing while you are not looking at it.

## Pull requests

- Keep each pull request to one change.
- Run the checks below and make sure they pass.
- Write self-explanatory code: clear names and short functions. Comment only what the code cannot say.
- Use [Conventional Commits](https://www.conventionalcommits.org/) in English, for example `fix(shell): keep pills above the taskbar after Explorer restarts`.
- Do not include real personal data in tests or screenshots: usage numbers, tokens, file paths with a user name.
- Changes to how the pills hide or show need a description of how you tested them by hand.

## Checks

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

By contributing, you agree that your contribution is licensed under the [GNU General Public License v3.0 or later](LICENSE).
