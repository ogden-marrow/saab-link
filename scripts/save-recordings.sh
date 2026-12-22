#!/bin/bash
# Copy every recording into recordings/ without the messages that spell out the car's identification number, and push.
set -euo pipefail
cd "$(dirname "$0")/.."
for log in ~/.local/share/saab-link/*.log; do
    [ -s "$log" ] || continue
    grep -vE ' (690|700)#' "$log" | gzip -n > "recordings/$(date -d "@$(basename "$log" .log)" +%Y-%m-%d_%H%M%S).log.gz"
done
git add recordings
git diff --cached --quiet -- recordings || git commit -qm "Save recordings from the car" -- recordings
git push -q
