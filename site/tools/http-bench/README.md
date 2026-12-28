# HTTP JSON benchmark

This is a loopback latency and sequential request-rate test against one route in
the released Tanda CLI, Express and FastAPI. Each request opens a new connection
and verifies the HTTP status and exact bytes. The framework processes are started
and shut down by the script.

Run these commands from this folder with Python 3.11 or newer, Node.js and the
Linux x64 Tanda 0.3.0 CLI. Point `--tanda` to an executable from the release.

```sh
python3 -m venv venv
venv/bin/pip install fastapi==0.115.12 uvicorn==0.34.2
npm install --no-audit --no-fund express@5.1.0
venv/bin/python run.py --tanda /path/to/tanda --out http.json
```

The checked-in measurements are in `site/src/data/http-benchmark.json`. This
test does not measure SSR, TLS, databases, or concurrent requests. The separate
language benchmarks measure whole command-line programs, including startup.
