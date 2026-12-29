#!/bin/sh
# /etc/cron.daily/notes-backup: one archive for each day, for two weeks.
set -eu
umask 077
mkdir -p /var/backups/notes
tar -czf "/var/backups/notes/$(date +%F).tar.gz" -C /var/lib/notes --exclude=.tanda .
find /var/backups/notes -name '*.tar.gz' -mtime +14 -delete
