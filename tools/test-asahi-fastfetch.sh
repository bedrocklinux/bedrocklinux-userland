#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
wrapper=src/slash-bedrock/libexec/asahi-fastfetch
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

cat >"$tmp/fastfetch" <<'PROBE'
#!/bin/sh
printf '%s\n' "$XDG_CONFIG_DIRS" "${BEDROCK_RESTRICT:-}" "$@"
PROBE
chmod +x "$tmp/fastfetch"

unset BEDROCK_RESTRICT BEDROCK_EXPLICIT_STRATUM XDG_CONFIG_DIRS
export PATH="$tmp:$PATH"
config=$(/bin/sh "$wrapper")
[[ $config == /etc/xdg:/bedrock/share/asahi ]]

export XDG_CONFIG_DIRS=/custom
config=$(/bin/sh "$wrapper" --config 'my config')
[[ $config == $'/custom:/bedrock/share/asahi\n\n--config\nmy config' ]]

config=$(BEDROCK_EXPLICIT_STRATUM=debian /bin/sh "$wrapper")
[[ $config == $'/custom\n1' ]]
config=$(BEDROCK_RESTRICT=1 /bin/sh "$wrapper")
[[ $config == $'/custom\n1' ]]

status=0
PATH="$tmp/missing" /bin/sh "$wrapper" 2>"$tmp/error" || status=$?
[[ $status == 127 && -s $tmp/error ]]
