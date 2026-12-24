cd editors/ide/app
./linux.sh && echo BUILT
cat out/SHA256SUMS*
echo "== deb"; timeout 700 ./linux.sh env REPORTER=tap PICTURES=/tanda/editors/ide/app/test/pictures/deb bash test/linux.sh deb
echo "== appimage"; timeout 700 ./linux.sh env REPORTER=tap PICTURES=/tanda/editors/ide/app/test/pictures/appimage bash test/linux.sh
cat /proc/loadavg
