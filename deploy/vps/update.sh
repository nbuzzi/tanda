#!/bin/sh
# usage: sudo ./update.sh FOLDER
# Puts the programs of FOLDER into /srv/notes, starts the server again, and goes back to the old ones when the new ones do not answer.
set -eu
new=/srv/notes/$(date +%Y%m%d-%H%M%S)
old=$(readlink /srv/notes/current || true)

# A program that is wrong does not get further than this line.
/usr/local/bin/tanda check "$1/api.tanda"
cp -r "$1" "$new"
chmod -R a+rX "$new"

switch() {
  ln -sfn "$1" /srv/notes/next
  mv -T /srv/notes/next /srv/notes/current
  systemctl restart notes
}
answers() {
  for _ in 1 2 3 4 5 6 7 8 9 10; do
    /usr/local/bin/tanda "$1/health.tanda" --read-only --allow-net=127.0.0.1:8080 > /dev/null 2>&1 && return 0
    sleep 1
  done
  return 1
}

switch "$new"
if answers "$new"; then
  echo "running: $new"
elif [ -n "$old" ]; then
  switch "$old"
  echo "the new version does not answer, so $old runs again. See: journalctl -u notes" >&2
  exit 1
else
  echo "it does not answer. See: journalctl -u notes" >&2
  exit 1
fi
