#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# Exercise the same stdin and file invocations users run, entirely offline.
set -euo pipefail
repo="$(cd "$(dirname "$0")/.." && pwd)"
helper="$repo/scripts/upgrade.sh"
# Keep the copyable commands identical across the README and shell help.
installer_help=$(bash "$repo/scripts/install.sh" --help)
helper_help=$(bash "$helper" --help)
for client in 'curl -fsSL' 'wget -qO-'; do
    prefix="$client https://raw.githubusercontent.com/aaronsb/agent-ways/main/scripts"
    preview="$prefix/upgrade.sh | bash -s --"
    install="$prefix/install.sh | bash -s -- --bootstrap"
    grep -Fxq "$preview" "$repo/README.md"
    grep -Fxq "$install" "$repo/README.md"
    [[ $installer_help == *"$install"* && $installer_help == *"$preview"* ]]
    [[ $helper_help == *"$preview"* ]]
done

root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
cd "$root"
export HOME="$root" TMPDIR="$root/scratch space" PATH="$root/bin:$PATH"
mkdir "$TMPDIR" bin
git init -q release
git -C release -c user.name=test -c user.email=test@example.invalid commit -qm initial --allow-empty
for tag in ways-v2.9.1 ways-v2.10.0 ways-v2.11.0-rc1 ways-v3.0.0 attend-v2.99.0; do
    git -C release tag "$tag"
done
git config --global url."file://$root/release".insteadOf https://github.com/aaronsb/agent-ways.git
cat > bin/gh <<'GH'
#!/usr/bin/env bash
set -eu
[[ "$1 $2 $3" == 'release download ways-v2.10.0' ]]
[[ "$4 $5 $6" == '--repo github.com/aaronsb/agent-ways --dir' ]]
[[ "$8 $9 ${10} ${11}" == '--pattern upgrade-1-to-2 --pattern checksums.txt' ]]
cd "$7"
cat > upgrade-1-to-2 <<'PY'
from pathlib import Path
import sys
Path.home().joinpath("ran").write_text(" ".join(sys.argv[1:]) or "preview")
PY
sha256sum upgrade-1-to-2 > checksums.txt
case ${FAULT:-} in
    download) exit 1 ;;
    corrupt) echo '# changed' >> upgrade-1-to-2 ;;
    missing) mv checksums.txt other ;;
    wrong-name) sed 's/$/.bak/' checksums.txt > other; mv other checksums.txt ;;
    duplicate) sha256sum upgrade-1-to-2 >> checksums.txt ;;
esac
GH
chmod +x bin/gh

echo preserve > upgrade-1-to-2
echo preserve > checksums.txt
bash -s -- < "$helper"
[[ $(cat ran) == preview ]]
bash -s -- --apply < "$helper"
[[ $(cat ran) == --apply ]]
bash "$helper" --apply
[[ $(cat ran) == --apply ]]
rm ran
for fault in download corrupt missing wrong-name duplicate; do
    if FAULT=$fault bash -s -- --apply < "$helper" >log 2>&1; then
        echo "Accepted $fault download" >&2
        exit 1
    fi
    grep -q 'upgrade.sh:' log
    [[ ! -e ran ]]
done
if bash "$helper" --app >log 2>&1; then exit 1; fi
grep -q 'Usage:' log
[[ ! -e ran && -z $(ls -A "$TMPDIR") ]]
[[ $(cat upgrade-1-to-2) == preserve && $(cat checksums.txt) == preserve ]]
echo 'Upgrade helper tests passed.'
