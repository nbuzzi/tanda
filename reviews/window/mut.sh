#!/bin/bash
# The tests of the crate on the repaired code, and then with one repair taken out at a time: the named test has to fail.
unset RUSTFLAGS; O=x/target/mut; rm -rf $O/w; mkdir -p $O/w; cp -r ../crates/window/src ../crates/window/examples ../crates/window/Cargo.toml $O/w/
sed -i 's/^version.workspace.*/version = "0.0.0"/; s/^edition.workspace.*/edition = "2021"/; s/^license.workspace.*//' $O/w/Cargo.toml; echo '[workspace]' >> $O/w/Cargo.toml
cd $O; export CARGO_TARGET_DIR=$PWD/target
t() { (cd w; ulimit -v 6000000; timeout 300 cargo test --lib "$@" 2>&1 | grep -E '^test .*FAILED|^test result|panicked at|^error|^  *(left|right):' -A1 | grep -v '^--' | cut -c1-220 | head -16); }
[ -z "$1" ] && { echo "--- as it is"; t; }; cp -r w/src good
ONLY=$1; m() { [ -n "$ONLY" ] && [[ "$1" != *"$ONLY"* ]] && return; echo "--- without: $1"; rm -rf w/src; cp -r good w/src; python3 - "$2" "$3" "$4" <<'P' && t $5
import sys
p='w/src/'+sys.argv[1]; s=open(p).read(); a,b=sys.argv[2:4]
assert s.count(a)>=1, ('not found', a)
open(p,'w').write(s.replace(a,b,1))
P
}
# As before: each read and each write has 10 s of its own.
m "5, one end for all reads" x11/wire.rs 'stream.wait(Some(left(end, SLOW)?)).map_err(lost)?;
        match stream.read(to)' 'let _ = end; stream.wait(Some(Duration::from_secs(10))).map_err(lost)?;
        match stream.read(to)' a_server_that_is_too_slow
m "5, one end for all writes" x11/wire.rs 'stream.wait(Some(left(end, "it does not take in anything")?)).map_err(lost)?;
        match stream.write(bytes) {' 'let _ = end; stream.wait(Some(Duration::from_secs(10))).map_err(lost)?;
        match stream.write(bytes) {
            Err(e) if e.kind() == ErrorKind::WouldBlock => return Err(lost("it does not take in anything")),' a_server_that_is_too_slow
m "7, the limits of a look" x11/wire.rs 'while bytes < LOOK.0 && (bytes < LOOK.1 || start.elapsed() < LOOK_TIME) {' 'let _ = (start, LOOK, LOOK_TIME); loop {' answers_that_nobody
m "8, a limit for the file" x11/auth.rs 'if std::fs::metadata(path).is_ok_and(|m| m.is_file()) {' 'if let Ok(all) = std::fs::read(path) { return all; }
    if std::fs::metadata(path).is_ok_and(|m| m.is_file()) {' a_file_of_keys
for g in "'´'" "'¨'" "'§'" "'©'" "'²'" "'½'" "'µ'"; do m "sign $g" font.rs "    ($g, " "    ('\\u{e000}', " letters_of_other; done
m "ș and ț" accents.rs SȘTȚsștț '' letters_of_other
