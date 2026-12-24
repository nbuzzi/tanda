#!/usr/bin/env bash
# Parts on Linux, one after the other. Results in review/out.
cd "$(dirname "$0")/.."; mkdir -p review/out; cd review; export PYTHONDONTWRITEBYTECODE=1 PYTHONUNBUFFERED=1
[[ ${1:-} = SAME=* ]] && export "$1" && shift
for t in "$@"; do n=${t%%:*}; a=; [[ $t = *:* ]] && a=${t#*:}; a=${a//,/ }
  case $n in points) a="-v $a";; stops|term|container|cases|race|more|long|locks|which|cuts|cuts2|fulldisk|ident|model|cost|silent|group|circles|nested|dropped|diskerr|revert|split|overlap|unmarked|byhand) ;; *) echo "no part $n"; continue;; esac
  f=out/$n${SAME:+_$SAME}$(echo "$a" | tr -c 'a-z0-9\n' _).txt; timeout -k 5 2000 python3 $n.py $a > $f 2>&1; echo "== $t ended with $?"; [ $n = points ] && grep -v '^[0-9]' $f || cut -c1-1100 $f; done
rm -f /dev/shm/tanda-rvsave-fault.so /dev/shm/tanda-rvsave-log; rm -rf /dev/shm/tanda-rvsave-* /var/tmp/tanda-rvsave-*
