#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
. src/slash-bedrock/share/common-code
trap - EXIT

check_mount() {
	local actual
	actual="$(asahi_vendor_firmware "$1" <<<"$2")"
	if [[ $actual != "$3" ]]; then
		printf 'expected "%s", got "%s" for "%s"\n' "$3" "$actual" "$2" >&2
		exit 1
	fi
}

for path in /lib/firmware/vendor /usr/lib/firmware/vendor; do
	check_mount "" "vendorfw $path tmpfs rw 0 0" "$path"
	check_mount "" "tmpfs $path tmpfs rw 0 0" ""
	check_mount "" "vendorfw $path ext4 rw 0 0" ""
	check_mount "" "vendorfw $path/other tmpfs rw 0 0" ""

	root=/bedrock/strata/primary
	check_mount "$root" "vendorfw $root$path tmpfs rw 0 0" "$root$path"
	check_mount "" "vendorfw $root$path tmpfs rw 0 0" ""
done
check_mount "" "" ""
