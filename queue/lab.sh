#!/usr/bin/env bash
# Runs a command on the Linux laboratory, on a copy of one worktree. For Linux tests: no Docker on this PC.
#   bash ~/tanda-lang/lab.sh WORKTREE 'COMMAND'     e.g. lab.sh tanda-platform-engine 'cargo test -p tanda-ide'
#   bash ~/tanda-lang/lab.sh --get WORKTREE PATH DEST   copies a result back
# Sends what git knows plus new files that are not ignored. Builds stay there between calls (target, node_modules).
set -euo pipefail
K=(-i "$HOME/.ssh/LAB_KEY" -o BatchMode=yes -o ConnectTimeout=15 -o ServerAliveInterval=30); H=LAB_USER@LAB_HOST
if [ "$1" = --get ]; then case "$2" in tanda-*|labctl) ;; *) exit 2;; esac; exec scp "${K[@]}" -r "$H:.labctl-work/tanda-pc-$2/$3" "$4"; fi
W=$1; CMD=$2; case "$W" in tanda-*|labctl) ;; *) echo "not a worktree of Tanda: $W"; exit 2;; esac
cd "$HOME/tanda-lang/$W"; D=".labctl-work/tanda-pc-$W"
load=$(ssh "${K[@]}" "$H" "cut -d. -f1 /proc/loadavg"); echo "load of the laboratory: $load of 12" >&2
# The rule of the laboratory: above 12 wait, or use few threads. So above 12 all of Tanda has ONE lane: one job at a time, 2 cores, 4 GB, the
# lowest priority, 40 minutes at most. LAB-FIRST has the order. No speed is measured then.
# Below 12 there are three lanes with 3 cores and 6 GB each, so that Tanda does not fill the machine at once.
lanes="tanda-pc"; LIMITS="-p MemoryMax=4G -p CPUQuota=200%"; NICE=19
if [ "$load" -lt 12 ] && [ ! -e "$HOME/tanda-lang/AFTER" ]; then lanes="tanda-pc tanda-pc2 tanda-pc3"; LIMITS="-p MemoryMax=6G -p CPUQuota=300%"; NICE=10; fi
# LAB-FIRST is the order, one worktree a line; the first of them that asked in the last 3 minutes goes first. A line goes away when its job has ended.
mkdir -p "$HOME/tanda-lang/asks"; touch "$HOME/tanda-lang/asks/$W"
while IFS= read -r first; do
  [ "$first" = "$W" ] && break
  if [ -n "$first" ] && [ -n "$(find "$HOME/tanda-lang/asks/$first" -mmin -3 2>/dev/null)" ]; then echo "The laboratory is busy, and $first goes first: try again in some minutes." >&2; exit 75; fi
done < <(tr -d '\r' < "$HOME/tanda-lang/LAB-FIRST" 2>/dev/null)
lane=$(ssh "${K[@]}" "$H" "for l in $lanes; do if flock -n \$HOME/.labctl-work/\$l.lane true; then echo \$l; break; fi; done")
if [ -z "$lane" ]; then echo "The laboratory is busy, and every lane of Tanda is taken: try again in some minutes. Do not use Docker on this PC instead." >&2; exit 75; fi
RUN="flock -n -E 75 \$HOME/.labctl-work/$lane.lane systemd-run --user --scope -q $LIMITS nice -n $NICE timeout -k 20 2400"
rm -f "$HOME/tanda-lang/asks/$W" # it does not wait any more, the next one may ask
{ git ls-files; git ls-files -o --exclude-standard; } | sort -u | while IFS= read -r f; do [ -f "$f" ] && printf '%s\n' "$f"; done > "$(git rev-parse --git-dir)/lab-list"
L="$(git rev-parse --git-dir)/lab-list"
mb=$(tr '\n' '\0' < "$L" | xargs -0 stat -c %s 2>/dev/null | awk '{s+=$1} END{print int(s/1e6)}')
if [ "$mb" -gt 200 ]; then echo "The upload would be $mb MB. Builds belong into target/ or target-*/, which are not sent. See: git ls-files -o --exclude-standard" >&2; exit 2; fi
ssh "${K[@]}" "$H" "mkdir -p $D && cat > $D/.lab-list" < "$L"
# files that are gone here go away there too; ignored results stay
tar -czf - -T "$L" | ssh "${K[@]}" "$H" "cd $D && { [ -f .lab-old ] && comm -23 .lab-old .lab-list | tr '\n' '\0' | xargs -0 -r rm -f -- ; true; } && tar -xzmf - && mv .lab-list .lab-old"
ssh "${K[@]}" "$H" "cd $D && export CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 && $RUN bash -lc $(printf %q "$CMD")" && c=0 || c=$?
# This turn is used: its line goes out of the order.
if [ $c != 75 ] && [ -f "$HOME/tanda-lang/LAB-FIRST" ]; then awk -v w="$W" 'd || $0 != w { print; next } { d = 1 }' "$HOME/tanda-lang/LAB-FIRST" > "$HOME/tanda-lang/LAB-FIRST.$$" && mv "$HOME/tanda-lang/LAB-FIRST.$$" "$HOME/tanda-lang/LAB-FIRST"; fi
exit $c
