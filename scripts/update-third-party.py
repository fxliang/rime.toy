#!/usr/bin/env python3
"""Refresh checked-in license material using Cargo's cache and GitHub CLI.

Requires Python 3.11+. Run cargo fetch --locked first. Pass --registry-src for
each additional Cargo registry/src directory. Network access is opt-in and uses
gh api; packaging only reads and validates the resulting local snapshots.
"""

import argparse
import base64
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tarfile
import tomllib


ROOT = Path(__file__).resolve().parent.parent
LICENSES = ROOT / "licenses"


def digest(path):
    # Git checkouts may use CRLF; binary data must remain byte-exact.
    data = path.read_bytes()
    if path.suffix.lower() in {".toml", ".lock", ".json", ".yaml", ".md", ".txt"}:
        data = data.replace(b"\r\n", b"\n")
    return hashlib.sha256(data).hexdigest()


def write(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8", newline="\n")


def gh_json(endpoint):
    for attempt in range(3):
        try:
            result = subprocess.run(
                ["gh", "api", endpoint], check=True, capture_output=True, timeout=45
            )
            return json.loads(result.stdout)
        except (subprocess.CalledProcessError, subprocess.TimeoutExpired):
            if attempt == 2:
                raise


def refresh_upstream():
    sources = json.loads((LICENSES / "sources.json").read_text(encoding="utf-8"))

    def fetch(source):
        repo, ref = source["repository"], source["ref"]
        # Resolve branch/tag names before fetching so provenance uses a commit.
        commit = ref if re.fullmatch(r"[0-9a-f]{40}", ref) else gh_json(
            f"repos/{repo}/commits/{ref}"
        )["sha"]
        content = gh_json(
            f"repos/{repo}/contents/{source['path']}?ref={commit}"
        )
        data = base64.b64decode(content["content"]).decode("utf-8")
        if source.get("extract") == "lua-license":
            match = re.search(r"/\*+\s*\n\* Copyright.*?\*+/", data, re.S)
            if not match:
                raise RuntimeError("Lua copyright/permission block not found")
            data = match.group(0) + "\n"
        return source, commit, data

    with ThreadPoolExecutor(max_workers=4) as pool:
        results = list(pool.map(fetch, sources))
    provenance = []
    for source, commit, data in results:
        write(LICENSES / source["output"], data)
        provenance.append({
            **source,
            "commit": commit,
            "url": f"https://github.com/{source['repository']}/blob/{commit}/{source['path']}",
        })
    write(LICENSES / "upstream.json", json.dumps(provenance, indent=2) + "\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--registry-src", action="append", type=Path, default=[])
    parser.add_argument("--refresh-upstream", action="store_true")
    args = parser.parse_args()
    if args.refresh_upstream:
        refresh_upstream()
    if not (LICENSES / "upstream.json").is_file():
        parser.error("Run with --refresh-upstream to collect upstream notices first.")

    cargo_home = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
    roots = [cargo_home / "registry" / "src", *args.registry_src]
    registries = [directory for root in roots for directory in sorted(root.glob("*"))]
    packages = tomllib.loads((ROOT / "Cargo.lock").read_text())["package"]
    table = [
        "# Cargo dependencies",
        "",
        "Generated from Cargo.lock by scripts/update-third-party.py.",
        "Includes build, test and non-Windows dependencies conservatively; this is",
        "not a claim that every listed crate is linked into the shipped EXEs.",
        "Full upstream copyright and license texts: [rust.txt](rust.txt).",
        "",
        "| Crate | Version | Upstream license expression |",
        "| --- | --- | --- |",
    ]
    sections, inventory = [], []
    for package in packages:
        if "source" not in package:
            continue
        if not package["source"].startswith("registry+"):
            raise RuntimeError(f"Review non-registry source: {package}")
        identity = f"{package['name']}-{package['version']}"
        archives = [
            registry.parent.parent / "cache" / registry.name / f"{identity}.crate"
            for registry in registries
        ]
        archive = next((path for path in archives if path.is_file()), None)
        if archive is None:
            raise RuntimeError(f"{identity}: missing crate archive; run cargo fetch --locked")
        if hashlib.sha256(archive.read_bytes()).hexdigest() != package["checksum"]:
            raise RuntimeError(f"{identity}: cached crate checksum differs from Cargo.lock")
        # Read the verified registry archive without extracting it. This avoids
        # relying on edited/unverified files in an existing unpacked source tree.
        with tarfile.open(archive, "r:gz") as crate:
            metadata = tomllib.loads(
                crate.extractfile(f"{identity}/Cargo.toml").read().decode("utf-8")
            )["package"]
            license_expression = metadata.get("license", metadata.get("license-file"))
            if not license_expression:
                raise RuntimeError(f"{identity}: no declared license")
            filenames = {
                member.name for member in crate.getmembers()
                if member.isfile() and any(
                    word in Path(member.name).name.lower()
                    for word in ("license", "licence", "copying", "notice", "copyright")
                )
            }
            if metadata.get("license-file"):
                filenames.add(f"{identity}/{metadata['license-file']}")
            root_licenses = {
                ("mlua-sys", "0.10.0"): ("e7fa8d75bb3947648605562694d03c1ce4c82b20", "mlua/MIT.txt"),
                **{(name, "2.0.6"): ("73043945031ca07ab283bcad9d0d45c0c01cb4c7", "wasmi/MIT.txt")
                   for name in ("wasmi", "wasmi_core", "wasmi_ir", "wasmi_collections")},
                ("wasmparser", "0.228.0"): ("e66235859a6ec0502bf6f9dcc358953eda4cafcc", "wasmparser/MIT.txt"),
            }
            fallback = root_licenses.get((package["name"], package["version"]))
            if not filenames and fallback:
                revision, license_path = fallback
                vcs = json.loads(crate.extractfile(f"{identity}/.cargo_vcs_info.json").read())
                if vcs["git"]["sha1"] != revision:
                    raise RuntimeError(f"{identity}: unexpected upstream license revision")
                # Published workspace crates omit root licenses; select MIT.
                texts = [("MIT.txt", (LICENSES / license_path).read_text())]
            elif not filenames:
                raise RuntimeError(f"{identity}: no license text; review manually")
            else:
                texts = [
                    (filename.removeprefix(identity + "/"),
                     crate.extractfile(filename).read().decode("utf-8"))
                    for filename in sorted(filenames)
                ]
        repository = metadata.get("repository", "")
        inventory.append({
            "name": package["name"], "version": package["version"],
            "license": license_expression, "repository": repository,
            "checksum": package["checksum"],
        })
        table.append(f"| {package['name']} | {package['version']} | {license_expression} |")
        sections.append(
            f"\n{'=' * 78}\n{identity}\nLicense: {license_expression}\n"
            f"Source: https://crates.io/crates/{package['name']}/{package['version']}\n"
            f"Repository: {repository}\n"
        )
        for filename, text in texts:
            sections.append(f"\n--- {filename} ---\n{text}\n")
    write(LICENSES / "rust.md", "\n".join(table) + "\n")
    write(LICENSES / "rust.txt", "".join(sections))

    # Any dependency/data update requires refreshing and reviewing this inventory.
    inputs = [
        ROOT / "Cargo.lock", ROOT / "scripts/librime-assets.json",
        LICENSES / "sources.json",
        *sorted(path for path in (ROOT / "shared").rglob("*") if path.is_file()),
    ]
    snapshots = [
        ROOT / "THIRD-PARTY-NOTICES.md",
        LICENSES / "rust.md", LICENSES / "rust.txt", LICENSES / "upstream.json",
        LICENSES / "weasel-rs.txt",
    ]
    for source in json.loads((LICENSES / "sources.json").read_text()):
        snapshots.append(LICENSES / source["output"])
    manifest = {
        "format": 1,
        "packages": inventory,
        "inputs": {path.relative_to(ROOT).as_posix(): digest(path) for path in inputs},
        "files": {path.relative_to(ROOT).as_posix(): digest(path) for path in snapshots},
    }
    write(LICENSES / "inventory.json", json.dumps(manifest, indent=2) + "\n")
    print(f"Collected license texts for {len(inventory)} locked crates and "
          f"{len(snapshots) - 4} upstream documents.")


if __name__ == "__main__":
    main()
