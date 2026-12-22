# Contributing to Glowtune Lite

Thanks for helping. Bug reports, fixes and ideas are all welcome.

## Report a bug
[Open an issue](../../issues/new/choose) using the bug form. A screenshot plus "what I did, what happened, what I expected" is usually enough to fix it.

## Change the code

1. Install [Rust](https://rustup.rs) and, on Windows, the Visual Studio C++ build tools. The right Rust version is picked up from `rust-toolchain.toml`.
2. Run the app:
   ```sh
   cargo run --release -p glowtune-lite
   ```
3. Read [docs/architecture.md](docs/architecture.md) to find your way around.
4. Before opening a pull request, make sure everything passes:
   ```sh
   ./scripts/check.sh
   ```
   (`scripts/check.ps1` does the same from PowerShell.)

### Guidelines
- Lite is the light one. Keep idle CPU near zero (no polling while nothing plays) and memory where it is. `scripts/measure.ps1` samples a running copy, so you can compare before and after.
- No web view in the main process.
- Never send user data anywhere new. If a change adds a network request, add it to [PRIVACY.md](PRIVACY.md) in the same pull request.
- Small pull requests with a clear description are easiest to review.
- Write commit messages that say what changed for the user, for example "Lyrics no longer cover the clock".

## Code of conduct
Be kind, assume good intent, and keep discussions about the work.
