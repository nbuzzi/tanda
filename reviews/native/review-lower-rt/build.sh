# Starts the build of the probe in the background, or shows how far it is.
D="$(cd "$(dirname "$0")/.."; pwd)"
export CARGO_TARGET_DIR="$D/target-lower-rt/probe"
cd "$D/review-lower-rt/probe" && nohup nice -n 10 cargo build --release > "$D/probe-build.log" 2>&1 &
sleep 2
