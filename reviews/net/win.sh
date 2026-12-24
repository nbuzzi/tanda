cd "$(dirname "$0")/.."; export PYTHONUTF8=1
for part in ${PARTS:-winx listen perm data waits opened}; do echo "== $part"; timeout 110 python review/$part.py > target/review-win-$part.txt 2>&1; echo "code $?"; done
rm -rf review/__pycache__
