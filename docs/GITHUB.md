# Publishing this project as a GitHub fork

**English** · [Español](es/GITHUB.md)

This guide assumes that you want to publish your work as a fork of the original repository, rather than as an unrelated repository. The source repository recorded in `Cargo.toml` is [AlvaroEPena/freeXplorer-rs](https://github.com/AlvaroEPena/freeXplorer-rs).

## 1. Fork the original repository on GitHub

1. Sign in to [GitHub](https://github.com/).
2. Open [the original freeXplorer-rs repository](https://github.com/AlvaroEPena/freeXplorer-rs).
3. Click **Fork**, choose your account as the owner, and create the fork. You can keep the repository name `freeXplorer-rs`.
4. Open your new repository and check that GitHub identifies it as a fork of `AlvaroEPena/freeXplorer-rs`.

A fork is a GitHub-hosted copy that retains its relationship with the original project. A ZIP upload or a new repository created from scratch does not preserve that relationship.

## 2. Clone your fork

On your fork's GitHub page, click **Code** and copy the HTTPS or SSH URL. In a terminal, run the matching command, replacing `YOUR-USERNAME` with your GitHub account name:

```sh
git clone https://github.com/YOUR-USERNAME/freeXplorer-rs.git
cd freeXplorer-rs
```

If you prefer SSH, use the SSH URL shown by GitHub instead. The clone contains a hidden `.git` directory; it stores the connection to your GitHub repository. **Do not delete or replace it.**

## 3. Copy the updated project files into the clone

The ZIP supplied for this update contains the project files but not the Git history. Extract it to a separate temporary folder. Then copy the *contents* of its `freeXplorer-rs-main` folder into the cloned `freeXplorer-rs` folder, allowing files to be overwritten.

- Copy hidden project files too, especially `.github/`, `.gitignore` and `.gitattributes`.
- Do **not** copy a `.git` directory from another project, and do not delete the `.git` directory already in your clone.
- Keep the clone's root layout: `Cargo.toml`, `README.md`, `crates/`, `docs/`, `.github/`, and the other project folders should be directly inside the repository root.
- The supplied working tree also contains two 64 MiB zero-filled files named `crates/fx-cli/test-device:to-4096` and `test-device:to-512`. The Rust tests create their simulated sector devices in memory and do not refer to these files, so `.gitignore` excludes them from new commits. They are left on disk in the prepared archive; do not force-add them unless you have verified that you need them.

On Linux, if `rsync` is installed, you can copy the extracted tree with:

```sh
rsync -av --exclude='.git' /path/to/extracted/freeXplorer-rs-main/ /path/to/freeXplorer-rs/
```

Replace both example paths with your real paths. On Windows, use File Explorer and make sure **Hidden items** are visible before copying the files.

## 4. Review, commit and push your changes

Back in the terminal opened inside your clone:

```sh
git status --short
```

Review the list. It should show the files that were added or changed. If it shows unexpected deletions, stop and check that you copied the correct folder and did not remove project files.

Create a working branch, commit the changes and push it to your fork:

```sh
git switch -c add-ci-and-bilingual-docs
git add -A
git commit -m "Add GitHub Actions and bilingual documentation"
git push -u origin add-ci-and-bilingual-docs
```

Then open your fork on GitHub. GitHub should offer to create a pull request from this branch into your fork's default branch. Review the changed files and merge that pull request when you are happy with it. You can also commit directly to your fork's default branch, but using a branch gives you a chance to review the changes first.

`origin` is the remote for **your fork**. The commands above push to your fork, not to the original project.

## 5. Enable GitHub Actions on the fork

GitHub does not run workflows in a fork until GitHub Actions has been enabled for that fork. After pushing the files:

1. Open your fork on GitHub and select **Actions**.
2. If GitHub asks whether to allow workflows, choose the option to enable them.
3. Open the **CI** workflow. It runs on pushes, pull requests and manual dispatches.
4. Open **Scheduled fuzzing** and use **Run workflow** for an initial manual run. If GitHub shows that the scheduled workflow is disabled, enable it from that workflow page as well.

The fuzzing schedule is once a week (Sunday at 05:23 UTC). Scheduled workflows in public forks are disabled by GitHub by default, and scheduled workflows only run from the repository's default branch. Check the Actions page rather than assuming that the schedule is active.

### What the workflows check

| Workflow | When it runs | What it does |
|---|---|---|
| `CI` (`ci.yml`) | Push, pull request, or manual run | Linux x64: formatting, Clippy and workspace tests. Linux ARM64 and Windows x64/ARM64: compile the full workspace and test targets. macOS: check `fx_core` and `fx_platform` (not the macFUSE mount layer). |
| `Coverage` (`coverage.yml`) | Push, pull request, or manual run | Linux x64: runs the whole workspace under `cargo llvm-cov` and writes a summary (per crate and the files with the lowest coverage) to the run page. HTML, LCOV, JSON and text reports are uploaded as a 14-day artifact. Low coverage shows code the tests don't run; it is not proof of a defect. |
| `Scheduled fuzzing` (`fuzz.yml`) | Weekly, or manually | Runs the four fuzz targets for a bounded 60-second session each. If a run fails and a crash input exists, it uploads that input as a 14-day artifact. |
| `Release` (`release.yml`) | Push a `v*` tag | Builds Linux, Windows, macOS Intel and macOS Apple silicon packages, calculates SHA-256 checksums and publishes a GitHub Release. Tags with a hyphen are marked as pre-releases. |

A green run means those automated checks passed on their GitHub runner. It does **not** prove that mounting drivers work at runtime or that formatting, restoring, repair and other write operations are safe on a physical Xbox drive. Continue to follow the [physical-drive test plan](../PHYSICAL_DISK_TEST_PLAN.md).

## 6. Keep the fork connected to the original project

To make it easy to receive future changes from the original repository, add it as a second remote. Run this once from your local clone:

```sh
git remote add upstream https://github.com/AlvaroEPena/freeXplorer-rs.git
git remote -v
```

You should see:

- `origin`: your GitHub fork (fetch and push).
- `upstream`: the original `AlvaroEPena/freeXplorer-rs` repository (normally fetch only).

To fetch updates from the original project:

```sh
git fetch upstream
git switch main
git merge upstream/main
git push origin main
```

If your default branch is not named `main`, replace `main` with its actual name. Git may report merge conflicts if both repositories changed the same lines; resolve those conflicts before committing and pushing. Do not use `git push upstream` unless you have permission and intentionally mean to contribute to the original repository.

You can also use GitHub's **Sync fork** button on the fork page to update the fork's default branch. For substantial changes, work on a separate branch and open a pull request back to the original repository only when you intend to propose your changes to its maintainers.

## 7. Update the repository URL in Cargo metadata

The workspace currently declares the original repository URL in the root `Cargo.toml`:

```toml
repository = "https://github.com/AlvaroEPena/freeXplorer-rs"
```

After creating your fork, you may change this to your fork's URL, for example `https://github.com/YOUR-USERNAME/freeXplorer-rs`. Replace the placeholder with your actual account name. This is package metadata; it does not configure Git remotes and does not change the fork relationship on GitHub.

## Useful GitHub documentation

- [Fork a repository](https://docs.github.com/en/pull-requests/how-tos/work-with-forks/fork-a-repo)
- [Configure a remote repository for a fork](https://docs.github.com/en/pull-requests/how-tos/work-with-forks/configuring-a-remote-repository-for-a-fork)
- [Sync a fork](https://docs.github.com/en/pull-requests/how-tos/work-with-forks/syncing-a-fork)
- [Enable workflows in a fork](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows)

## 8. Publish a version and its binaries

This fork uses a tag-triggered workflow. The workspace version is currently `1.0.0-rc.2`; the matching Git tag is
`v1.0.0-rc.2`. The `v` is part of the Git tag, not the Cargo package version.

After the version changes have been merged into `main`, create and push the tag from your local clone:

```sh
git switch main
git pull --ff-only origin main
git tag -a v1.0.0-rc.2 -m "freeXplorer-rs 1.0.0-rc.2"
git push origin v1.0.0-rc.2
```

Pushing a tag that begins with `v` starts `.github/workflows/release.yml`. It builds both programs in release mode on
GitHub-hosted runners and publishes one archive per target:

| Archive target | GitHub runner | Contents |
|---|---|---|
| `linux-x86_64` | Ubuntu 24.04 x64 | CLI and GUI binaries in a `.tar.gz` archive |
| `linux-aarch64` | Ubuntu 24.04 ARM64 | CLI and GUI binaries in a `.tar.gz` archive |
| `windows-x86_64` | Windows Server 2025 x64 | CLI and GUI `.exe` files in a `.zip` archive |
| `windows-aarch64` | Windows 11 ARM64 | Native ARM64 CLI and GUI `.exe` files in a `.zip` archive |
| `macos-x86_64` | macOS 15 Intel | CLI binary and Finder-launchable `.app` bundle in a `.tar.gz` archive |
| `macos-aarch64` | macOS 15 Apple silicon | CLI binary and Finder-launchable `.app` bundle in a `.tar.gz` archive |

Each archive includes the license, third-party notices, both README languages, documentation, manual pages and packaging
files. Linux also includes the desktop icon; macOS includes a basic `.app` bundle for the GUI, with an icon and `Info.plist`. A `.sha256` checksum file is uploaded alongside each archive. Both Linux architectures are built on Ubuntu 24.04 (glibc 2.39) so
that they share a consistent baseline; Linux distributions with an older glibc may not run these binaries.

A tag containing a hyphen, such as `v1.0.0-rc.2`, is automatically published as a **pre-release**. A tag such as
`v1.0.0` is published as a regular release. The workflow checks that the version in the root `Cargo.toml` matches the
tag before building; update the workspace version, the internal path-dependency version requirements and `Cargo.lock`
together before creating a new tag. Tags are immutable release identifiers: use a new version for another build instead
of moving an already-published tag.

The GitHub runners can compile all six targets, but they cannot test these binaries with a physical Xbox drive or
validate every ARM64 device/driver combination. The macOS release is not code-signed or notarized, and the Windows
executables are not Authenticode-signed. Windows users
may need the Microsoft Visual C++ Redistributable; WinFsp is required only for mounting. Linux users need FUSE 3 to
mount. macOS users need a compatible macFUSE installation to mount. See [Building](BUILDING.md) for runtime dependencies
and the platform validation limits.

The release workflow requires GitHub Actions to be enabled on the fork and the repository's Actions settings to permit
workflows to create releases. It uses the repository-provided `GITHUB_TOKEN` with `contents: write`; no personal access
token or stored signing secret is required.

## Updating Rust dependencies

When changing dependency versions or adding/removing dependencies, run `cargo update`, review the `Cargo.lock` diff, and commit it together with the manifests. The Release workflow uses `--locked`, so it intentionally fails when the lockfile is out of sync. Then run `cargo fmt --all`, `cargo check --workspace --all-targets`, `cargo test --workspace`, and `cargo clippy --workspace --all-targets -- -D warnings`.
