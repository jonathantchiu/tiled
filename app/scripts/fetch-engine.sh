#!/bin/zsh
# Puts the pinned OpenCode program where the app build expects it.
set -euo pipefail
version=2.6.7
app=${0:A:h:h}
target=$app/src-tauri/binaries/opencode-aarch64-apple-darwin
local=$app/../engine-test/node_modules/@opencode/cli-darwin-arm64/bin/opencode
temp=$(mktemp -d)
trap 'rm -rf "$temp"' EXIT

if [[ -f $local ]]; then
  cp "$local" "$temp/opencode"
else
  (cd "$temp" && npm pack "@opencode/cli-darwin-arm64@$version" --silent && tar xzf ./*.tgz && mv package/bin/opencode opencode)
fi
found=$(env -i HOME="$temp" PATH=/usr/bin:/bin XDG_CONFIG_HOME="$temp/c" XDG_DATA_HOME="$temp/d" XDG_CACHE_HOME="$temp/h" XDG_STATE_HOME="$temp/s" "$temp/opencode" --version)
[[ $found == *$version* ]] || { echo "expected OpenCode $version, found: $found" >&2; exit 1 }
mkdir -p "${target:h}"
mv "$temp/opencode" "$target"
echo "OpenCode $version is ready"
