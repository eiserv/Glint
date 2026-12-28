"""Collects the license texts of every crate that is linked into the programs.

Run with `python scripts/third-party.py` after a change of dependencies.
"""

import json
import pathlib
import subprocess

ROOT = pathlib.Path(__file__).resolve().parent.parent
TARGET = "x86_64-pc-windows-msvc"

command = ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", TARGET]
metadata = json.loads(subprocess.check_output(command, cwd=ROOT))
packages = {p["id"]: p for p in metadata["packages"]}
nodes = {n["id"]: n for n in metadata["resolve"]["nodes"]}


def is_macro(package):
    return any("proc-macro" in t["kind"] for t in packages[package]["targets"])


linked, pending = set(), list(metadata["workspace_members"])
while pending:
    current = pending.pop()
    if current in linked:
        continue
    linked.add(current)
    for dependency in nodes[current]["deps"]:
        # Build scripts and macros only run on the developer's computer.
        if any(k["kind"] is None for k in dependency["dep_kinds"]) and not is_macro(dependency["pkg"]):
            pending.append(dependency["pkg"])

texts = {}
for package in sorted((packages[i] for i in linked if packages[i]["source"]), key=lambda p: p["name"]):
    folder = pathlib.Path(package["manifest_path"]).parent
    files = sorted(f for f in folder.iterdir() if f.name.lower().startswith("license"))
    # All of them can be used under the MIT license, which asks for its text to be included.
    chosen = next((f for f in files if "mit" in f.name.lower()), files[0] if files else None)
    if chosen is None or "MIT" not in package["license"]:
        raise SystemExit(f"{package['name']} needs a manual check: {package['license']}")
    text = "\n".join(line.rstrip() for line in chosen.read_text(encoding="utf-8").strip().splitlines())
    texts.setdefault(text, []).append(package["name"])

lines = ["# Third-party licenses", "", "Glint includes the following Rust crates under the MIT license.", ""]
for text, names in sorted(texts.items(), key=lambda item: item[1]):
    lines += [f"## {', '.join(names)}", "", "```text", text, "```", ""]
output = ROOT / "THIRD-PARTY-LICENSES.md"
output.write_text("\n".join(lines), encoding="utf-8", newline="\n")
print(f"{output.name}: {sum(map(len, texts.values()))} crates, {len(texts)} texts")
