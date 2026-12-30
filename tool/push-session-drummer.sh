#!/bin/bash
# Commit working-tree changes and push them to the session-drummer branch
# on https://github.com/jmantra/jdrummer. GitHub main is left alone.
set -euo pipefail
cd "$(dirname "$0")/.."

BRANCH=session-drummer
REMOTE_URL=git@github.com:jmantra/jdrummer.git
MSG="${1:-Update jdrummer}"

if git remote get-url origin >/dev/null 2>&1; then
  current="$(git remote get-url origin)"
  case "$current" in
    git@github.com:jmantra/jdrummer.git|https://github.com/jmantra/jdrummer.git|https://github.com/jmantra/jdrummer)
      ;;
    *)
      echo "origin is $current, expected $REMOTE_URL" >&2
      exit 1
      ;;
  esac
else
  git remote add origin "$REMOTE_URL"
fi

if git show-ref --verify --quiet "refs/heads/$BRANCH"; then
  git checkout "$BRANCH"
else
  git checkout -b "$BRANCH"
fi

if [ "$(git rev-parse --abbrev-ref HEAD)" = main ]; then
  echo "refusing to push from main" >&2
  exit 1
fi

if [ -n "$(git status --porcelain)" ]; then
  git add -A
  if [ -n "$(git status --porcelain)" ]; then
    git commit -m "$MSG"
  fi
fi

git push -u origin "$BRANCH"
