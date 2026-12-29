#!/bin/sh
# usage: sudo ./update.sh FOLDER
# Starts the programs of FOLDER beside the ones that run, on the other port. When they answer, Caddy sends the visitors there, and the old
# server ends. When they do not, nothing has changed for anybody.
set -eu
tanda=/usr/local/bin/tanda
upstream=/etc/caddy/notes.upstream

# A program that is wrong gets no further than this line.
"$tanda" check "$1/api.tanda"

old=$(sed -n 's/^to 127.0.0.1://p' "$upstream" 2> /dev/null || true)
if [ "$old" = 8080 ]; then new=8081; else new=8080; fi

release=/srv/notes/releases/$(date +%Y%m%d-%H%M%S)
mkdir -p /srv/notes/releases
cp -r "$1" "$release"
chmod -R a+rX "$release"
ln -sfn "$release" "/srv/notes/$new"
systemctl restart "notes@$new"

tries=0
until "$tanda" "$release/health.tanda" --read-only "--allow-net=127.0.0.1:$new" -- "$new" > /dev/null 2>&1; do
  tries=$((tries + 1))
  if [ "$tries" = 10 ]; then
    systemctl stop "notes@$new"
    echo "the new version does not answer, and the old one goes on. See: journalctl -u notes@$new" >&2
    exit 1
  fi
  sleep 1
done

echo "to 127.0.0.1:$new" > "$upstream"
systemctl reload caddy
systemctl enable --quiet "notes@$new"
if [ -n "$old" ]; then
  # Requests that the old one has already get their answers.
  sleep 2
  systemctl disable --quiet --now "notes@$old"
fi
echo "running: $release on port $new"
