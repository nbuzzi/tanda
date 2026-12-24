#!/usr/bin/env bash
# Builds the IDE for Linux into out/: an AppImage and a .deb, in a container with Ubuntu 22.04, so that they run on older systems too.
# Needs Docker and the network. usage: ./linux.sh            builds
#                                      ./linux.sh COMMAND... runs a command in the same container, for example its tests
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/../../.." && pwd)
docker build -q -t tanda-ide-build - < "$here/linux.Dockerfile" > /dev/null
mkdir -p "$here/target/home"
[ $# -gt 0 ] || set -- node build.mjs
# As this user, so that nothing in the folder belongs to root. With a Docker without root, its root is this user already.
user=(--user "$(id -u):$(id -g)")
case $(docker info -f '{{.SecurityOptions}}') in *rootless*) user=() ;; esac
# Everything that is loaded or built stays in target/.
exec docker run --rm --init --cpus "${CPUS:-2}" --memory "${MEMORY:-4g}" --shm-size 512m "${user[@]}" \
  -v "$root:/tanda" -w /tanda/editors/ide/app -e HOME=/tanda/editors/ide/app/target/home -e CARGO_HOME=/tanda/editors/ide/app/target/home/cargo \
  -e CARGO_TARGET_DIR=/tanda/editors/ide/app/target/linux -e CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}" -e CARGO_INCREMENTAL=0 \
  -e CARGO_PROFILE_DEV_DEBUG="${CARGO_PROFILE_DEV_DEBUG:-0}" tanda-ide-build "$@"
