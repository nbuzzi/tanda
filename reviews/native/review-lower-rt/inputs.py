"""Writes the inputs of bench/speed into a folder."""
import sys
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "bench/speed"))
import run
out = Path(sys.argv[1]); out.mkdir(parents=True, exist_ok=True)
run.make_inputs(out)
