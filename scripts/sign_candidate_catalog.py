#!/usr/bin/env python3
"""Sign local candidate targets and publish metadata, catalogue and reviewed receipts."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
RECEIPT_NAME = re.compile(r"[A-Za-z0-9_-][A-Za-z0-9_.-]{0,239}\.acceptance\.json\Z")


def public_targets(input_targets: Path, signed_targets: dict) -> dict[str, bytes]:
    catalogue = input_targets / "catalogue.json"
    if catalogue.is_symlink() or not catalogue.is_file():
        raise ValueError("public catalogue must be a regular file")
    payloads = {catalogue.name: catalogue.read_bytes()}
    receipt_names = set()
    for entry in json.loads(payloads[catalogue.name])["entries"]:
        evidence = entry.get("compatibility", {}).get("evidence")
        if isinstance(evidence, str):
            name = evidence.partition("#")[0]
            if name.endswith(".acceptance.json"):
                if not RECEIPT_NAME.fullmatch(name) or ".." in name:
                    raise ValueError("invalid public acceptance receipt name")
                receipt_names.add(name)
    for name in sorted(receipt_names):
        receipt = input_targets / name
        if receipt.is_symlink() or not receipt.is_file():
            raise ValueError(f"public acceptance receipt must be a regular file: {name}")
        payloads[name] = receipt.read_bytes()

    files = {}
    for name, data in payloads.items():
        digest = hashlib.sha256(data).hexdigest()
        target = signed_targets.get(name)
        if target is None or target["length"] != len(data) or target["hashes"]["sha256"] != digest:
            raise ValueError(f"public target differs from signed metadata: {name}")
        files[f"{digest}.{name}"] = data
    return files


def sign(tuftool: Path, root_metadata: Path, private_key: Path, input_targets: Path,
         private_output: Path, public_output: Path, version: int, expires: str) -> None:
    private_output = private_output.resolve()
    public_output = public_output.resolve()
    if ROOT in private_output.parents or private_output == ROOT:
        raise ValueError("full signing output must be outside the source repository")
    if ROOT in private_key.resolve().parents or private_key.resolve() == ROOT:
        raise ValueError("private signing key must be outside the source repository")
    if public_output.exists() or private_output.exists():
        raise FileExistsError("choose fresh output directories")
    command = [str(tuftool), "create", "--key", str(private_key), "--outdir", str(private_output),
               "--root", str(root_metadata), "--add-targets", str(input_targets),
               "--snapshot-expires", expires, "--snapshot-version", str(version),
               "--targets-expires", expires, "--targets-version", str(version),
               "--timestamp-expires", expires, "--timestamp-version", str(version)]
    subprocess.run(command, check=True)
    metadata = private_output / "metadata"
    targets_name = f"{version}.targets.json"
    signed_targets = json.loads((metadata / targets_name).read_bytes())["signed"]["targets"]
    payloads = public_targets(input_targets, signed_targets)
    public_output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".forge-store-tuf-", dir=public_output.parent) as directory:
        stage = Path(directory) / "tuf"
        (stage / "metadata").mkdir(parents=True)
        (stage / "targets").mkdir()
        for name in ("1.root.json", targets_name, f"{version}.snapshot.json", "timestamp.json"):
            shutil.copyfile(metadata / name, stage / "metadata" / name)
        shutil.copyfile(root_metadata, stage / "trusted-root.json")
        for name, data in payloads.items():
            (stage / "targets" / name).write_bytes(data)
        if public_output.exists():
            raise FileExistsError("choose a fresh public output directory")
        stage.rename(public_output)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("tuftool", "root-metadata", "private-key", "input-targets", "private-output", "public-output"):
        parser.add_argument("--" + name, required=True, type=Path)
    parser.add_argument("--version", required=True, type=int)
    parser.add_argument("--expires", required=True)
    args = parser.parse_args()
    if args.version < 1:
        raise ValueError("TUF role version must be positive")
    sign(args.tuftool, args.root_metadata, args.private_key, args.input_targets,
         args.private_output, args.public_output, args.version, args.expires)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
