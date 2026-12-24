# make NAME COMMIT FOLDER TARGET BINARY cargo-arguments: takes the old binary away, builds, and says what it is. Nothing old can run.
S0=$SECONDS; say() { echo "=== $1 ($((SECONDS - S0)) s)"; }
make() {
  local name=$1 commit=$2 dir=$3 target=$4 bin=$4/$5 log; shift 5; log=$(mktemp); rm -f "$bin"
  if (set -e; cd "$dir"; CARGO_TARGET_DIR="$target" cargo build "$@") > "$log" 2>&1 && [ -x "$bin" ]; then
    echo "BINARY $name, commit $commit, sha256 $(sha256sum "$bin" | cut -c1-16)"; rm -f "$log"
  else grep -E "^error" -A9 "$log" | head -60; tail -3 "$log"; echo "FAILED JOB: $name was not built, its parts do not run"; rm -f "$log"; return 1; fi
}
