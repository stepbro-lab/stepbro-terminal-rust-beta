#!/bin/sh
# Prints the release notes for a version from assets/changelog.json: scripts/release-notes.sh 0.2.0-beta.1
set -eu
cd "$(dirname "$0")/.."
version="$1"
file() { echo "\`StepbroTerminal-$version-$1\`"; }

changes=$(jq -r --arg v "$version" '
  .[] | select(.version == $v) |
  "**\(.headline)**\n",
  ([["new", "New"], ["improved", "Improved"], ["fixed", "Fixed"]][] as [$kind, $title] |
    [.changes[] | select(.kind == $kind) | "- \(.text)"] | select(length > 0) |
    "### \($title)\n\n\(join("\n"))\n")
' assets/changelog.json)
[ -n "$changes" ] || { echo "no changelog entry for $version" >&2; exit 1; }
printf '%s\n\n' "$changes"

cat <<NOTES
### Download

- **Windows**: $(file win-x64.exe)
- **macOS**: $(file mac-arm64.dmg) for Apple Silicon, $(file mac-x64.dmg) for Intel
- **Linux**: $(file linux-amd64.deb) for Ubuntu and Debian, $(file linux-amd64.tar.gz) for other distributions

The builds are not signed yet, so Windows and macOS warn the first time you open them. On Windows click "More info" and then "Run anyway"; on macOS, if the app is blocked, open System Settings › Privacy & Security and click "Open Anyway".
NOTES
