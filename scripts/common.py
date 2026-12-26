"""What every package we build has in common: the hub, its platform and the licenses."""
import json
import pathlib
import platform
import re
import shutil
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]
DIST = ROOT / "dist"
EXE = "motionstage.exe" if sys.platform == "win32" else "motionstage"
SYSTEM = {"darwin": "macos", "win32": "windows"}.get(sys.platform, "linux")
MACHINE = {"arm64": "arm64", "aarch64": "arm64"}.get(platform.machine().lower(), "x64")
VERSION = re.search(r'^version = "(.+)"', (ROOT / "hub/Cargo.toml").read_text(), re.M).group(1)


# Libraries without a license file of their own. What they say about it, from their README or source.
BY_HAND = {
    "openh264": "The Rust wrapper is Copyright (c) Ralf Biedert, under the same BSD 2-Clause terms as Cisco's code in openh264-sys2.",
    "openh264-sys2": "The Rust wrapper is Copyright (c) Ralf Biedert, under the same BSD 2-Clause terms as Cisco's code below.",
    "yasna": "Copyright 2016 Masaki Hara. Used under the Apache License 2.0, which is in our own license file.",
}


def build_hub():
    subprocess.run(["cargo", "build", "--release", "--locked"], cwd=ROOT / "hub", check=True)


def copy_hub(folder):
    folder.mkdir(parents=True, exist_ok=True)
    shutil.copy2(ROOT / "hub/target/release" / EXE, folder / EXE)


def copy_licenses(folder):
    """Ours, and those of every Rust library inside the hub. Most of them ask for that."""
    shutil.copy2(ROOT / "LICENSE", folder)
    shutil.copy2(ROOT / "NOTICE", folder)
    host = re.search(r"host: (\S+)", subprocess.run(["rustc", "-vV"], capture_output=True, text=True, check=True).stdout).group(1)
    meta = json.loads(subprocess.run(["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", host], cwd=ROOT / "hub",
                                     stdout=subprocess.PIPE, text=True, check=True).stdout)
    packages = {p["id"]: p for p in meta["packages"]}
    needs = {n["id"]: [d["pkg"] for d in n["deps"] if any(k["kind"] is None for k in d["dep_kinds"])] for n in meta["resolve"]["nodes"]}
    todo, inside = [meta["resolve"]["root"]], set()
    while todo:
        at = todo.pop()
        if at not in inside:
            inside.add(at)
            todo += needs[at]
    texts = {}
    for p in sorted((packages[i] for i in inside if i != meta["resolve"]["root"]), key=lambda p: (p["name"], p["version"], p["id"])):
        who = "%s %s (%s)" % (p["name"], p["version"], p["license"] or "see below")
        root = pathlib.Path(p["manifest_path"]).parent
        for where in (root.iterdir(), root.rglob("*")):  # C code inside a library may bring its own, deeper down
            found = [f.read_text(errors="replace").strip() for f in sorted(where)
                     if f.is_file() and re.match(r"(?i)(licen[cs]e|copying|copyright|notice|unlicense)", f.name)]
            if found:
                break
        if p["name"] in BY_HAND:
            found.insert(0, BY_HAND[p["name"]])
        if not found:
            print("No license text for %s, add it to BY_HAND" % who, file=sys.stderr)
            found = ["No license file in the package. %s" % (p["repository"] or "")]
        for text in found:
            texts.setdefault(text, []).append(who)
    parts = ["The MotionStage hub is under the Apache License 2.0. It contains these libraries, and Rust's own, which are in\n"
             "THIRD_PARTY_RUST.html. Their licenses follow.\n"]
    parts += ["%s\n%s\n\n%s\n" % ("=" * 80, "\n".join(who), text) for text, who in texts.items()]
    (folder / "THIRD_PARTY.txt").write_text("\n".join(parts), encoding="utf-8")
    sysroot = subprocess.run(["rustc", "--print", "sysroot"], capture_output=True, text=True, check=True).stdout.strip()
    rustup, homebrew = (pathlib.Path(sysroot) / "share/doc" / d / "COPYRIGHT-library.html" for d in ("rust", "rustc"))
    if not (rustup.exists() or homebrew.exists()):
        sys.exit("This Rust came without its licenses. Use the one from https://rustup.rs")
    if not rustup.exists():
        print("The license page of this Rust leaves out the libraries inside it. That is fine for your own use. "
              "To pass the package on, build it with the Rust from https://rustup.rs", file=sys.stderr)
    shutil.copy2(rustup if rustup.exists() else homebrew, folder / "THIRD_PARTY_RUST.html")
