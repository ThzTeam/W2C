# Contributing to W2C

Thanks for wanting to help! W2C (Web to Code) is young, so there is plenty to do, and every kind of contribution is welcome: new drivers, fixes, docs, examples and bug reports.

## Where to send your work

All contributions go to the **`dev`** branch.

1. Fork the repository and create a branch **from `dev`**.
2. Make your change.
3. Open a pull request **targeting `dev`**.

Please do not open pull requests against `main`. The maintainers merge `dev` into `main` when a release is ready.

## What we need most: new drivers

W2C is only as useful as the languages it can talk to. Python and Rust are the first drivers; we want many more (C, Go, Node.js, Java, Lua, ...).

A driver lives in its own folder:

```
drivers/<language>/   the driver library, a README with usage and a driver.json
examples/<name>/      a small working example (HTML in a web/ folder + driver code)
```

A driver is any program or library that speaks the protocol documented in the README ("Writing a driver in another language"). Before opening a pull request, make sure that it:

- sends the `ready` message first, announcing the exposed method names;
- answers every call with exactly one `result` or `error` message;
- can push `event` messages to the page;
- writes **only** protocol messages to stdout (logs go to stderr);
- exits when stdin is closed;
- offers an idiomatic way to expose functions (for example a decorator in Python, a registration call in C or Go);
- reports exceptions or errors back to the page instead of crashing;
- depends on as little as possible (the standard library when the language allows it);
- includes an example under `examples/` that runs with `w2c run`, plus short instructions in the driver's own README;
- is registered with a `driver.json`, so it shows up in [LANGUAGES.md](LANGUAGES.md) (see below).

### Register the driver

Add a `driver.json` next to your code:

```json
{
  "name": "Go",
  "status": "experimental",
  "requires": "Go 1.22+",
  "description": "One or two sentences about the driver.",
  "example": "examples/go-hello",
  "command": "go run ./examples/go-hello"
}
```

`status` is `experimental`, `beta` or `stable`. `example` is a folder that contains a `web/` directory, and `command` is what runs the driver (it goes after `--` in `w2c run`). Then regenerate the list and commit the result:

```sh
python3 scripts/gen_languages.py
```

Do not edit `LANGUAGES.md` by hand. `python3 scripts/gen_languages.py --check` exits with an error when the file is out of date.

If you think the protocol needs to change to support your language, open an issue first so we can discuss it before the change spreads to every driver.

## Other ways to help

- **Bridge (`bridge/`, Rust):** bug fixes, robustness, platform support (macOS, Windows), performance.
- **Web client (`web/w2c.js`):** reconnection, better errors, new helpers.
- **Docs and examples:** clearer explanations, tutorials, more demos.
- **Bug reports:** open an issue with the steps to reproduce, your OS, the versions of Rust and of the driver language, and the output of `w2c run` (remove the token from the URL).

## Development setup

```sh
cargo build --manifest-path bridge/Cargo.toml

./bridge/target/debug/w2c run \
  --web examples/hello/web \
  -- python3 examples/hello/main.py
```

Requirements: Rust 1.92+ and Python 3.8+ (for the Python driver and example). The Rust driver itself needs Rust 1.75+. To work on the native window, also install the WebKitGTK development packages (see "Native window" in the README) and build with `--features webview`.

Before you push, run:

```sh
cargo fmt --manifest-path bridge/Cargo.toml
cargo clippy --manifest-path bridge/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path bridge/Cargo.toml
cargo fmt --manifest-path drivers/rust/Cargo.toml
cargo clippy --manifest-path drivers/rust/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path drivers/rust/Cargo.toml
python3 scripts/gen_languages.py --check
python3 -m unittest discover -s scripts -p "test_*.py"
tests/e2e.sh        # needs Node.js 22+; uses the debug build of the bridge
tests/e2e.sh rust   # same checks against the Rust driver
node --test tests/reconnect.test.js   # w2c.js reconnection logic (no bridge needed)
```

and check that the example still works in a browser. The same checks run in CI on every push and pull request.

## Code style

- Code, comments, identifiers and documentation are written in **English**.
- Keep it clean and small: one focused change per pull request, no unrelated refactors.
- **Rust:** `cargo fmt` and no `clippy` warnings.
- **Python:** 3.8+ compatible, standard library only, type hints on public functions.
- **JavaScript:** plain JS, no dependencies, no build step.
- Add or update the docs when you change behavior.

## Commit messages

We follow [Conventional Commits](https://www.conventionalcommits.org/):

```
feat(driver-go): add Go driver with Expose and Emit
fix(bridge): drop pending calls when a client disconnects
docs: explain the driver protocol
```

Common types: `feat`, `fix`, `docs`, `refactor`, `test`, `chore`.

## Pull request checklist

- [ ] The pull request targets `dev`.
- [ ] It builds, and `cargo fmt` / `cargo clippy` are clean.
- [ ] I ran an example end to end.
- [ ] I updated the docs (README, driver README) if needed.
- [ ] For a new driver: it follows every point in "What we need most", and I ran `python3 scripts/gen_languages.py`.

## Releasing (maintainers)

Binaries for Linux, macOS, Windows and FreeBSD are built and published by GitHub Actions when a version tag is pushed.

1. On `dev`, set the new version everywhere and add its notes to the changelog:

   ```sh
   python3 scripts/release.py bump 0.3.0
   cargo build --manifest-path bridge/Cargo.toml   # refreshes bridge/Cargo.lock
   ```

   Then add a `## v0.3.0` section to [CHANGELOG.md](CHANGELOG.md), in the same style as the previous ones. Its text becomes the release notes.
2. Check it: `python3 scripts/release.py check-version` and `python3 scripts/release.py notes v0.3.0`.
3. Optional dry run: in the repository's **Actions** tab, run the **Release** workflow by hand on `dev` (use **Run workflow**). It builds every binary and keeps them as artifacts for 7 days, without publishing anything.
4. Open a pull request from `dev` to `main` and merge it with **Create a merge commit**. `main` is protected, so pushing to it directly is rejected. Do not squash or rebase: the release tag must point to a commit that stays in the history of `main`.

   ```sh
   gh pr create --base main --head dev --title "Release v0.3.0" --body "See CHANGELOG.md"
   gh pr merge --merge
   ```

   (The same can be done on the repository's Pull requests page.)
5. Tag the merge commit on `main` and push the tag. This starts the release:

   ```sh
   git switch main && git pull origin main
   git tag -a v0.3.0 -m "W2C v0.3.0"
   git push origin v0.3.0
   ```
6. Bring `dev` back in line with `main`:

   ```sh
   git switch dev && git merge --ff-only main && git push origin dev
   ```

The workflow refuses to publish if the tag does not match the version in the files, or if the changelog has no section for it. A version with a suffix (for example `0.3.0-rc.1`) is published as a pre-release. The release is only created when every build succeeds, so a failure leaves nothing half published.

If a build fails, fix the problem on `dev`, merge it to `main` through a pull request, delete the tag and create it again:

```sh
git tag -d v0.3.0
git push origin :refs/tags/v0.3.0
```

Changes that do not touch the released files (for example this guide) do not need a new release: only pushing a tag publishes one.

## Security issues

Please do not report vulnerabilities in public issues. Use GitHub's private "Report a vulnerability" option in the repository's Security tab instead.

## License

By contributing, you agree that your work is released under the same license as the project (see `LICENSE`).
