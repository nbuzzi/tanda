import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from taskkit import make_main, python_module, rng_for, write_tree

PAYMENTS = """# Settings of the payments client.
# Times are in seconds.

[production]
url = "https://payments.example.com/v2"
connect_timeout = 5
# until a request is given up
request_timeout = 45
pool_size = 20

[production.retry]
attempts = 3
wait = 10

[sandbox]
url = "https://sandbox.payments.example.com/v2"
connect_timeout = 5
request_timeout = 90
pool_size = 2
"""


def files():
    rng = rng_for("01")
    tree = {"config/payments.toml": PAYMENTS, "README.md": "# Shop\n\nSettings are in `config/`.\n"}
    for name in ["mail", "search", "storage", "cache"]:
        tree[f"config/{name}.toml"] = (
            f"[production]\nurl = \"https://{name}.example.com\"\nrequest_timeout = {rng.randrange(5, 40)}\n\n"
            f"[sandbox]\nurl = \"https://sandbox.{name}.example.com\"\nrequest_timeout = {rng.randrange(41, 80)}\n")
    for name in ["orders", "stock", "mail", "search", "users", "reports", "invoices", "payments"]:
        for part in ["api", "store", "rules"]:
            tree[f"src/{name}/{part}.py"] = python_module(rng)
    return tree


if __name__ == "__main__":
    make_main(lambda root: write_tree(root, files()))
