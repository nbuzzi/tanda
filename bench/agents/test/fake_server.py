"""Stands in for `tanda mcp`. With the argument `mute` it says nothing."""
import json
import sys

for line in sys.stdin:
    message = json.loads(line)
    if "mute" in sys.argv:
        break
    if message["method"] == "initialize":
        result = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "tanda", "version": "0.0"}}
    elif message["method"] == "tools/list":
        result = {"tools": [{"name": "run", "inputSchema": {"type": "object"}}]}
    else:
        continue
    print(json.dumps({"jsonrpc": "2.0", "id": message["id"], "result": result}), flush=True)
