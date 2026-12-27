# Working with this fork

| Branch | What it is |
|---|---|
| `main` | An exact copy of [upstream](https://github.com/jonaswre/openshell-project). Never commit here. Local only: it is not on the fork's GitHub page. |
| `dev` | `main` plus our changes. Installations are built from it. |
| anything else | One change, branched off `dev` and merged back into it. |

In a new clone, add upstream so that it can be fetched but not pushed to, and create `main` from it:

```bash
git remote add upstream https://github.com/jonaswre/openshell-project.git
git remote set-url --push upstream DISABLED
git fetch --no-tags upstream main && git branch --no-track main FETCH_HEAD
gh repo set-default ketur/openshell-project   # gh would offer pull requests to upstream otherwise
```

## Make a change

```bash
git switch dev && git switch -c my-change
# ... commit ...
git switch dev && git merge my-change && git push
```

Describe it in `CHANGELOG.fork.md`. Leave the version in `Cargo.toml` to upstream; changing it
would conflict with every one of its releases.

## Install

```bash
curl -fsSL https://raw.githubusercontent.com/ketur/openshell-project/dev/scripts/install.sh | sh
```

This builds `dev` as it is on GitHub, so push first. Run it again to update. To try something else:

```bash
curl -fsSL https://raw.githubusercontent.com/ketur/openshell-project/dev/scripts/install.sh \
  | OSBX_REF=my-change sh                          # another branch, tag or commit
OSBX_REPO="$PWD" OSBX_REF=my-change scripts/install.sh   # a local commit, not pushed
```

`osbx version` shows upstream's version number, without a hint that it is this fork.

## Take over upstream's changes

```bash
scripts/sync-upstream.sh          # --push also pushes the new branch
```

It moves `main` forward and merges it into a new `sync/...` branch made from `dev`. Look at the
result, run the tests, then:

```bash
git switch dev && git merge --ff-only sync/<name> && git push
```

- On a conflict `dev` is untouched and the script says how to go on or give up.
- Through a pull request instead: base `dev`, and **"Create a merge commit"**. A squash makes git
  forget what was merged, and the next sync conflicts again.

## Release

Not needed for installing osbx. The desktop app is only downloaded from releases, so `OSBX_GUI=1`
needs one. A release is a tag on `dev`: upstream's version plus a fourth number that starts at 1
again with every upstream version.

```bash
git switch dev && git tag v0.2.0.1 && git push origin v0.2.0.1
```

GitHub then builds the binaries and publishes them. Other pushes are only linted and tested. For
binaries without a release: `gh workflow run CI --ref dev`, then download them from that run.

- **Never push all tags** (`git push --tags`). Upstream's tags would publish upstream's code as a
  release of this fork, without our changes.

## Rust version in CI

CI uses the version in `.github/actions/rust/rust-toolchain.toml`, because every change of it
compiles everything again. Dependabot proposes a new one each quarter; merge it when CI passes. Do
not wait for that when a dependency needs a newer Rust, or a release fixes a security problem or a
compiler bug that affects us: change the line. Local builds and `scripts/install.sh` do not use it.
