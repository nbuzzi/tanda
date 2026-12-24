#!/bin/bash
# The tests of the crate on the repaired code, and then with one repair taken out at a time: the named test has to fail.
unset RUSTFLAGS; O=x/target/mut; rm -rf $O/w; mkdir -p $O/w; cp -r ../crates/window/src ../crates/window/examples ../crates/window/Cargo.toml $O/w/
sed -i 's/^version.workspace.*/version = "0.0.0"/; s/^edition.workspace.*/edition = "2021"/; s/^license.workspace.*//' $O/w/Cargo.toml; echo '[workspace]' >> $O/w/Cargo.toml
cd $O; export CARGO_TARGET_DIR=$PWD/target
t() { (cd w; ulimit -v 6000000; timeout 300 cargo test --lib "$@" 2>&1 | grep -E '^test .*FAILED|^test result|panicked at|^error|^  *(left|right):' -A1 | grep -v '^--' | cut -c1-220 | head -16); }
[[ -z "$1" || "$1" = "as it is only" ]] && { echo "--- as it is"; t; }; cp -r w/src good
ONLY=$1; m() { [ -n "$ONLY" ] && [[ "$1" != *"$ONLY"* ]] && return; echo "--- without: $1"; rm -rf w/src; cp -r good w/src; python3 - "$2" "$3" "$4" <<'P' && t $5
import sys
p='w/src/'+sys.argv[1]; s=open(p).read(); a,b=sys.argv[2:4]
assert s.count(a)>=1, ('not found', a)
open(p,'w').write(s.replace(a,b,1))
P
}
m "the time of a picture for the one sent again" x11.rs 'result.and_then(|()| self.again())' '{ self.server.end = Some(Instant::now() + self.server.patience); let r = result.and_then(|()| self.again()); self.server.end = None; r }' a_picture_that_is_sent_again
m "giving up when no byte is taken" x11/wire.rs 'if again(&e) && last.elapsed() >= patience' 'if again(&e) && last.elapsed() > patience * 9999' a_server_that_takes_nothing
m "the end of a write" x11/wire.rs 'left(end, FULL)?.min(patience)' '{ let _ = end; patience }' a_few_bytes
m "a part of the time for each address" x11/auth.rs '/ (addresses.len() - i) as u32' '/ (1 + i - i) as u32' each_address
m "the end of a wait for a socket" x11/auth.rs 'wait.recv_timeout(time).unwrap_or_else(|_| Err(ErrorKind::TimedOut.into()))' '{ let _ = time; wait.recv().unwrap() }' a_socket_that_nobody
m "the right place of a part" x11.rs '[wide, high, left, top]' '[wide, high, 0 * left, top]' ''
m "big-endian" x11.rs 'if big { pixel.to_be_bytes() }' 'if big { pixel.to_le_bytes() }' ''
