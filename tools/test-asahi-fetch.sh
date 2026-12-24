#!/usr/bin/env bash
set -euo pipefail

test -f /work/src/tools/test-asahi-fetch.sh
test "$(readlink /proc/self/ns/mnt)" != "$(readlink /proc/1/ns/mnt)"
fetch() {
	/bedrock/bin/brl fetch "$@"
}

/bedrock/libexec/setfattr -n user.bedrock.arch -v aarch64 /bedrock/strata/bedrock
fetch --list >/tmp/profiles
grep -qx alpine /tmp/profiles
if grep -Eq "asahi|bananas|nixos-m1" /tmp/profiles; then exit 1; fi
if fetch asahi-alarm >/tmp/error 2>&1; then exit 1; fi
test ! -e /bedrock/strata/asahi-alarm
if fetch -A asahi-alarm >/tmp/error 2>&1; then exit 1; fi
if fetch --list-asahi >/tmp/error 2>&1; then exit 1; fi
if /bedrock/bin/brl asahi --help >/tmp/error 2>&1; then exit 1; fi

# shellcheck source=src/slash-bedrock/share/bash/completion/brl
. /bedrock/share/bash/completion/brl
suggestions() (
	set +eu
	COMP_WORDS=(brl "$@" "")
	COMP_CWORD=$(($# + 1))
	_brl brl "${COMP_WORDS[COMP_CWORD]}" "${COMP_WORDS[COMP_CWORD-1]}"
	printf '%s\n' "${COMPREPLY[@]}"
)
commands() {
	/bedrock/bin/brl --help
	fetch --help
	suggestions
	suggestions fetch
	suggestions asahi
}
commands >/tmp/commands
if grep -Ei 'asahi|check-elf|doctor' /tmp/commands; then exit 1; fi

# give only this mount namespace a supported device tree
printf 'apple,t8112\0' >/tmp/compatible
mount --bind /tmp/compatible /sys/firmware/devicetree/base/compatible
diagnostics="$(fetch --list-asahi)"
grep -q "^exherbo-asahi Exherbo " <<<"$diagnostics"
grep -q "^nixos-m1 NixOS " <<<"$diagnostics"

/bedrock/bin/brl --help | grep 'asahi'
fetch --help | grep -- '--list-asahi'
suggestions | grep -x asahi
suggestions fetch | grep -x -- --list-asahi
suggestions asahi | grep -x doctor
/bedrock/bin/brl asahi check-elf /usr/bin/bash
/bedrock/bin/brl asahi info | grep 'page size: 16384 bytes'
if fetch nixos-m1 >/tmp/error 2>&1; then exit 1; fi
grep -F NixOS /tmp/error
test ! -e /bedrock/strata/nixos-m1
expected="asahi-alarm
debian-bananas-trixie
fedora-asahi-remix
gentoo-asahi
void-asahi"
fetch --list >/tmp/profiles
diff -u <(echo "$expected") /tmp/profiles
test "$(fetch -L -a aarch64)" = "$expected"
fetch -L -a x86_64 >/tmp/foreign
test ! -s /tmp/foreign
test "$(fetch --list-asahi | awk 'NF == 1')" = "$expected"
while read -r profile; do
	test "$(fetch -A "$profile")" = aarch64
	case "$profile" in
	debian-bananas-trixie) release=trixie ;;
	fedora-asahi-remix) release=45 ;;
	*) release=rolling ;;
	esac
	test "$(fetch -R "$profile")" = "$release"
done </tmp/profiles

# use the same shell and awk as brl fetch
/bedrock/libexec/busybox sh <<'PROFILES'
set -eu
profiles=/bedrock/share/brl-fetch/distros
for profile in asahi-alarm fedora-asahi-remix gentoo-asahi void-asahi; do
	. "$profiles/$profile"
	trap - EXIT
	asahi_verify_chroot_commands() {
		test "$#" -gt 1 || exit 1
		for command do
			test "$command" != '\' || exit 1
		done
	}
	asahi_profile_verify
done
. "$profiles/gentoo-asahi"
trap - EXIT
digest=$(gentoo_digest SHA512 stage3.tar.xz <<DIGESTS
# BLAKE2B HASH
$(printf '%0128d' 1)  stage3.tar.xz
# SHA512 HASH
$(printf '%0128d' 2)  stage3.tar.xz
$(printf '%0128d' 3)  stage3.tar.xz.CONTENTS.gz
DIGESTS
)
test "$digest" = "$(printf '%0128d' 2)"
test -z "$(printf '# BLAKE2B HASH\nabc  stage3.tar.xz\n' | gentoo_digest SHA512 stage3.tar.xz)"
. "$profiles/fedora-asahi-remix"
trap - EXIT
target_dir=$(mktemp -d)
mkdir -p "$target_dir/etc/dnf"
cat >"$target_dir/repomd" <<'XML'
<data type="primary">
  <checksum type="sha256">abc</checksum>
  <location href="repodata/main.zst"/>
  <size>42</size>
</data>
<data type="other">
  <size>99</size>
</data>
XML
test "$(asahi_repomd_primary_field checksum "$target_dir/repomd")" = abc
test "$(asahi_repomd_primary_field location "$target_dir/repomd")" = repodata/main.zst
test "$(asahi_repomd_primary_field size "$target_dir/repomd")" = 42
printf '[main]\nexclude = existing\n[repo]\nexclude=other\n' >"$target_dir/etc/dnf/dnf.conf"
asahi_dnf_exclude
grep -q '^exclude=existing,.*kernel-16k' "$target_dir/etc/dnf/dnf.conf"
grep -qx 'exclude=other' "$target_dir/etc/dnf/dnf.conf"
PROFILES
