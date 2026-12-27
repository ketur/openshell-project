#!/usr/bin/env bash
#
# Brings upstream's changes in: updates main, then merges main into a new branch made from
# dev. dev itself is never touched, so a conflict costs nothing. See FORK.md.
#
#   scripts/sync-upstream.sh           # local only
#   scripts/sync-upstream.sh --push    # also pushes the new branch to origin; main stays local
set -euo pipefail

die() { echo "ERROR: $*" >&2; exit 1; }

# In a function, so bash has read all of it before a branch switch replaces this file.
main() {
  local push=0 wt version branch
  case "${1:-}" in
    --push) push=1 ;;
    "") ;;
    *) die "unknown option: $1 (only --push)" ;;
  esac
  cd "$(git rev-parse --show-toplevel)"
  git remote get-url upstream >/dev/null 2>&1 \
    || die "no remote 'upstream'. Add it: git remote add upstream https://github.com/jonaswre/openshell-project.git"
  git show-ref --verify --quiet refs/heads/main || die "no local branch 'main' - FORK.md, first section, says how to create it"
  git show-ref --verify --quiet refs/heads/dev || die "no local branch 'dev'"
  [ -z "$(git status --porcelain)" ] || die "uncommitted changes here - commit them first"

  # Without tags: upstream's v0.3.0 pushed to the fork by accident would run upstream's
  # own release job there and become the release osbx-gui is downloaded from.
  git fetch --quiet --no-tags upstream main
  git merge-base --is-ancestor main FETCH_HEAD \
    || die "main has commits that upstream does not have. It must stay a copy: move them to dev."
  local new; new="$(git rev-parse FETCH_HEAD)"
  # A branch that is checked out somewhere can only be moved there, together with its files.
  wt="$(git worktree list --porcelain | awk '/^worktree /{w=substr($0,10)} $0=="branch refs/heads/main"{print w}')"
  if [ -n "$wt" ]; then
    git -C "$wt" merge --quiet --ff-only "$new" || die "could not update main in $wt"
  else
    git branch --quiet -f main "$new"
  fi
  echo ">> main is at $(git log -1 --format='%h %s' main)"

  if git merge-base --is-ancestor main dev; then
    echo ">> dev already contains it. Nothing to merge."
    return 0
  fi
  echo ">> New from upstream:"
  git log --oneline --no-merges dev..main | sed 's/^/   /'

  version="$(git show main:Cargo.toml | sed -n 's/^version = "\(.*\)"/\1/p' | head -n1)"
  branch="sync/${version}-$(git rev-parse --short main)"
  ! git show-ref --verify --quiet "refs/heads/$branch" \
    || die "branch $branch exists already - finish it, or delete it and start again"
  git switch --quiet -c "$branch" dev
  if ! git merge --no-edit -m "Merge upstream $version into dev" main; then
    echo
    echo ">> Both sides changed the same lines. dev is untouched; you are on $branch."
    echo "   Edit the files above, then:   git add -A && git commit"
    echo "   Or give up:                   git merge --abort && git switch dev && git branch -D $branch"
    exit 2
  fi
  if [ "$push" -eq 1 ]; then git push -u origin "$branch"; fi
  echo
  echo ">> Merged on $branch. Run the tests, then take it over:"
  echo "     git switch dev && git merge --ff-only $branch"
}

main "$@"; exit
