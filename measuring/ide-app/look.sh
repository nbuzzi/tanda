cd editors/ide/app
./linux.sh bash -c 'dpkg -c out/*.deb; dpkg -I out/*.deb; cd /tmp; /tanda/editors/ide/app/out/*.AppImage --appimage-extract >/dev/null; cd squashfs-root; ls -la . apprun-hooks; cat apprun-hooks/*; file AppRun* ; strings AppRun* | grep "=%s\|=.*%s" ; ls usr/bin'
timeout 1200 ./linux.sh env REPORTER=tap bash test/linux.sh deb
