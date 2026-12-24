cd review/win; mkdir -p bin
for v in vm main proof bad hole; do [ -e bin/vmrun-$v.exe ] && continue
  how="--release"; dir=release; [ $v = proof ] && { how=""; dir=debug; export CARGO_PROFILE_DEV_OPT_LEVEL=1 CARGO_PROFILE_DEV_DEBUG=0; } || unset CARGO_PROFILE_DEV_OPT_LEVEL
  echo "== $v $(date +%T)"; (cd $v && CARGO_TARGET_DIR=../target-$v timeout 800 cargo build $how -q -p tanda-vm --example vmrun 2>&1 | tail -30) ; cp target-$v/$dir/examples/vmrun.exe bin/vmrun-$v.exe
done; ls -la bin; date +%T
