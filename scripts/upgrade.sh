#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# Self-contained so a 1.x user can run this without checking out 2.x.
# Keep the migration itself in the release's upgrade-1-to-2.
set -euo pipefail

usage() {
    cat <<'HELP'
Usage: bash upgrade.sh [--apply]

Preview the Ways 1.x to 2.x upgrade with either command.
  curl -fsSL https://raw.githubusercontent.com/aaronsb/agent-ways/main/scripts/upgrade.sh | bash -s --
  wget -qO- https://raw.githubusercontent.com/aaronsb/agent-ways/main/scripts/upgrade.sh | bash -s --

Review the plan and close agents and attend-chat before appending --apply.
HELP
}

fail() { echo "upgrade.sh: $*" >&2; exit 1; }

main() {
    if (( $# > 0 )); then
        [[ $# == 1 ]] || { usage >&2; exit 2; }
        case $1 in
            --apply) ;;
            -h|--help) usage; exit 0 ;;
            *) usage >&2; exit 2 ;;
        esac
    fi

    for tool in git gh python3; do
        command -v "$tool" >/dev/null || fail "Install $tool first."
    done

    repo=aaronsb/agent-ways
    # Each component has its own tags. Ignore prereleases and take the
    # highest numeric Ways 2.x version, just like the standalone upgrader.
    tag=$(git ls-remote --tags --refs --sort=-version:refname "https://github.com/$repo.git" 'ways-v2.*' |
        awk -F/ '$3 ~ /^ways-v2\.[0-9]+\.[0-9]+$/ && NF == 3 && !found { print $3; found=1 }')
    [[ -n $tag ]] || fail 'No stable Ways 2.x tag found.'

    work=$(mktemp -d)
    trap 'rm -rf -- "$work"' EXIT
    echo "Downloading the $tag upgrader..."
    gh release download "$tag" --repo "github.com/$repo" --dir "$work" \
        --pattern upgrade-1-to-2 --pattern checksums.txt ||
        fail "Could not download $tag. Check gh auth status and the release assets."

    # Python is already required. Check only this exact asset and reject
    # duplicate entries, even if one happens to match.
    python3 -I - "$work" <<'PY'
from hashlib import sha256
from pathlib import Path
import sys

folder = Path(sys.argv[1])
asset = folder / "upgrade-1-to-2"
try:
    rows = (folder / "checksums.txt").read_text().splitlines()
    hashes = [row.split()[0] for row in rows
              if row.split()[1:] in ([asset.name], ["*" + asset.name])]
    if hashes != [sha256(asset.read_bytes()).hexdigest()]:
        sys.exit("upgrade.sh: Missing, duplicate or incorrect SHA-256 for upgrade-1-to-2.")
except OSError as error:
    sys.exit(f"upgrade.sh: {error}")
PY
    echo "Verified upgrade-1-to-2 (SHA-256)."
    python3 -I "$work/upgrade-1-to-2" "$@"
}

main "$@"
