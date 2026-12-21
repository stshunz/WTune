"""Verify WTune 1.0.0 runtime libraries or retrieve their Debian source packages."""
import argparse
import concurrent.futures
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile
from urllib.parse import urlparse

ROOT = Path(__file__).resolve().parents[1]
DB = json.loads((ROOT / "docs/debian-sources.json").read_text())


def digest(path):
    h = hashlib.sha256()
    with path.open("rb") as f:
        for part in iter(lambda: f.read(1024 * 1024), b""):
            h.update(part)
    return h.hexdigest()


def fetch(item):
    path, url, expected = item
    if path.exists():
        if digest(path) != expected:
            raise ValueError(f"{path} differs, existing file kept")
        return
    with tempfile.TemporaryDirectory(dir=path.parent) as tmp:
        output = Path(tmp) / "download"
        subprocess.run(["curl", "--proto", "=https", "--proto-redir", "=https",
                        "-fsSL", "--retry", "2", "--max-time", "180", url,
                        "-o", output], check=True)
        if digest(output) != expected:
            raise ValueError(f"SHA256 mismatch for {url}")
        output.rename(path)
    print(path.name, flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--lib", type=Path, help="check the original release library directory")
    parser.add_argument("--download", type=Path, help="fetch and verify the indexed sources")
    args = parser.parse_args()
    if args.lib:
        delta = set(p.name for p in args.lib.iterdir()) ^ set(DB)
        if delta:
            raise ValueError(f"Inventory differs: {sorted(delta)}")
    items = {}
    for name, info in DB.items():
        if not (ROOT / info["notice"]).is_file() or not info["sources"]:
            raise ValueError(name)
        if args.lib and digest(args.lib / name) != info["sha256"]:
            raise ValueError(f"{name} differs from the original build")
        for record in info["sources"]:
            url = record["url"]
            parts = urlparse(url)
            if parts.scheme != "https" or parts.hostname != "deb.debian.org":
                raise ValueError(url)
            key = Path(parts.path).name
            pair = (url, record["sha256"])
            if items.setdefault(key, pair) != pair:
                raise ValueError(key)
    print(f"{len(DB)} libraries, {len(items)} source files")
    if args.download:
        args.download.mkdir(exist_ok=True, parents=True)
        with concurrent.futures.ThreadPoolExecutor(4) as pool:
            list(pool.map(fetch, [(args.download / k, *v) for k, v in items.items()]))


if __name__ == "__main__":
    main()
