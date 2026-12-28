# Publishing a version

For the maintainer. An agent may prepare all of it, up to the tag. Publishing the draft is a decision of a person.

## A version

1. **Is it time?** No open report with the label `damage` or `wrong`. CI is green on `main`.
2. **Choose the number.** Until 1.0: `0.x+1.0` when a program that worked stops working, `0.x.y+1` otherwise. CHANGELOG.md tells which it is.
3. **In one pull request:**
   - `version` in the first lines of `Cargo.toml`, then `cargo check`, which writes it into `Cargo.lock`.
   - In `CHANGELOG.md`, the name `## Unreleased` becomes `## 0.3.0 (2027-01-31)`, and a new, empty `## Unreleased` goes on top.
   - What the website says about its version: `site/src/brand.mjs` and the page `status`.
4. **Merge it, and put the tag on that commit:**

   ```sh
   git switch main && git pull
   git tag -a v0.3.0 -m "Tanda 0.3.0" && git push origin v0.3.0
   ```

5. `release.yml` compares the tag with `Cargo.toml` and `CHANGELOG.md`, runs all tests on every system, builds, starts each binary once, and makes a **draft** with five packages and `SHA256SUMS`:

   | Package | For |
   |---|---|
   | `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu` | Linux with glibc 2.35 or newer |
   | `x86_64-pc-windows-msvc` | Windows |
   | `aarch64-apple-darwin`, `x86_64-apple-darwin` | macOS |

6. **Read the draft.** Its text is the section of the changelog, and below it GitHub lists the pull requests. Take a package, compare its sum (`sha256sum -c SHA256SUMS --ignore-missing`), and run a program with it.
7. **Publish it.** Then tell the issues whose repair is in it ([feedback.md](feedback.md)).

When a step of the workflow fails, nothing is public yet. Repair it on `main`, delete the tag (`git push --delete origin v0.3.0`) and the draft, and set the tag again. **A version that was published is never replaced:** a mistake
in it gets the next number.

The `tanda` in a package is also the runtime that `tanda build --runtime` takes on another system, so nothing may be cut out of it: `strip` that removes the table of sections makes it useless for that.

The packages are not signed. macOS and Windows warn about that when somebody downloads them with a browser. The crates are not on crates.io.

## The IDE

Two scripts, one for each system. Each builds the screen, the command `tanda`, the window and its packages from the source, and writes them with their sums into `editors/ide/app/out/`. They publish nothing, and `release.yml` does not call them yet: whoever makes the release adds the files to the draft by hand.

| On | Run | Gives |
|---|---|---|
| Windows, with Rust (msvc) and Node 22.14 or newer | `editors/ide/app/windows.ps1` | `tanda-ide-VERSION-windows-x64-setup.exe`, for the current user, and `tanda-ide-VERSION-windows-x64-portable.zip` |
| Linux, with Docker | `editors/ide/app/linux.sh` | `tanda-ide-VERSION-linux-x64.AppImage` and `tanda-ide-VERSION-linux-x64.deb` |

- The version is in three files, and the build ends when they differ: `Cargo.toml`, `editors/ide/app/Cargo.toml` and `editors/ide/app/package.json`. Then `cargo check` in `editors/ide/app` for its `Cargo.lock`.
- Linux is built in Ubuntu 22.04 (`linux.Dockerfile`), so the packages need glibc 2.35 or newer. The `.deb` also needs WebKitGTK 4.1 of the system; the AppImage brings its own.
- The first build loads the tools for the packages: NSIS and the bootstrapper of WebView2 on Windows, linuxdeploy on Linux. They stay in `target/`.
- The installer needs no administrator. It gets WebView2 from Microsoft only when the computer has none, and it asks whether `.tanda` files open with the program. With `/S` it asks nothing and leaves them alone.
- **Try what was built** before it goes into a draft. The commands are in [editors/ide/app/README.md](../editors/ide/app/README.md#tests).
- The packages are not signed. Windows shows a warning (SmartScreen) at the first start.

## The website

`npm run build` in `site/` writes `site/dist`, static files for any host. [site/README.md](../site/README.md) has the variables.

`site.yml` can publish it on GitHub Pages with each change on `main`. It is off until somebody

1. chooses "GitHub Actions" as the source, under Settings, Pages, and writes the domain there;
2. adds the variable `PAGES` with the value `true`, under Settings, Secrets and variables, Actions, Variables.

With another host, leave it off.

## Once, for a new repository

- Settings, Code security: private vulnerability reporting, because SECURITY.md links to it.
- Settings, Rules: `main` takes changes only through pull requests, with the checks of CI.
- The labels:

  ```sh
  for name in report damage wrong crash confusing slow missing; do gh label create "$name" --repo nbuzzi/tanda; done
  ```

## The pinned actions

Every action in `.github/workflows` stands with the hash of a commit, because a tag can be moved to another code. Dependabot proposes new ones each month. To compare one by hand:

```sh
gh api repos/actions/checkout/commits/v7.0.1 --jq .sha
```
