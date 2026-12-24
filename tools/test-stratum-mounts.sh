#!/usr/bin/env bash
set -euo pipefail

# keep the guest's own mounts outside this namespace
test -f /work/src/tools/test-stratum-mounts.sh
test "$(readlink /proc/self/ns/mnt)" != "$(readlink /proc/1/ns/mnt)"
test ! -e /bedrock/strata/test-layer
test ! -e /bedrock/strata/other
mkdir -p /bedrock/run/enabled_strata
for name in test-layer other; do
	root=/bedrock/strata/$name
	mkdir -p "$root/sys/fs/cgroup"
	mount --bind "$root" "$root"
	mount --rbind /sys "$root/sys"
done
touch /bedrock/run/enabled_strata/test-layer
root=/bedrock/strata/test-layer
(
	cd "$root/sys/fs/cgroup"
	/bedrock/libexec/busybox sh /bedrock/share/systemd/stop-fuse-filesystems.sh
)
if mountpoint -q "$root"; then exit 1; fi
mountpoint -q /sys/fs/cgroup
mountpoint -q /bedrock/strata/other/sys/fs/cgroup
