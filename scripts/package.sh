#!/usr/bin/env bash
# Builds release installers for this OS into target/packages.
# Usage: scripts/package.sh [formats]   e.g. app,dmg | nsis,wix | deb,appimage
set -euo pipefail
cd "$(dirname "$0")/.."

if ! command -v cargo-packager >/dev/null; then
  echo "cargo-packager missing: cargo install cargo-packager --locked" >&2
  exit 1
fi

case "$(uname -s)" in
  Darwin) default=app,dmg ;;
  Linux) default=deb,appimage ;;
  *) default=nsis ;;
esac

# CI=true makes the DMG step skip its Finder window layout (AppleScript), which can hang or
# leave the image mounted when run headless.
CI=true cargo packager -p tinker-app --release -f "${1:-$default}"
ls -lh target/packages | grep -v '^total'
