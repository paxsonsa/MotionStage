#!/usr/bin/env python3
"""Build what other people need to put their DCC on stage. The hub is inside both.

    scripts/build_sdk.py [--skip-hub]

Writes to dist/:
    motionstage-<version>-py3-none-<platform>.whl   the Python package
    motionstage-cpp-<version>-<platform>.zip        the C++ client with its guide
"""
import argparse
import os
import platform
import shutil
import subprocess
import sys

from common import DIST, MACHINE, ROOT, SYSTEM, VERSION, build_hub, copy_hub, copy_licenses


def wheel_platform():
    if SYSTEM == "macos":
        return "macosx_11_0_arm64" if MACHINE == "arm64" else "macosx_10_12_x86_64"  # the oldest Rust builds for
    if SYSTEM == "windows":
        return "win_arm64" if MACHINE == "arm64" else "win_amd64"
    libc = platform.libc_ver()[1].split(".")
    return "manylinux_%s_%s_%s" % (libc[0], libc[1], platform.machine())


def fresh(name, source, *skip):
    out = DIST / name
    if out.exists():
        shutil.rmtree(out)
    shutil.copytree(source, out, ignore=shutil.ignore_patterns("__pycache__", "build", ".*", *skip))
    copy_licenses(out)
    return out


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--skip-hub", action="store_true", help="use the hub that is already built")
    ap.add_argument("--offline", action="store_true", help="build the wheel with cached tools only")
    a = ap.parse_args()
    if not a.skip_hub:
        build_hub()

    out = fresh("wheel", ROOT / "python", "tests", "uv.lock", "*.egg-info")
    copy_hub(out / "motionstage/bin")
    subprocess.run(["uv", "build", "--wheel", "--out-dir", str(DIST), str(out)] + ["--offline"] * a.offline,
                   env=dict(os.environ, MOTIONSTAGE_WHEEL=wheel_platform()), check=True)

    out = fresh("motionstage-cpp", ROOT / "cpp")
    copy_hub(out / "bin")
    (out / "docs/images").mkdir(parents=True)
    for doc in ("PROTOCOL.md", "docs/dcc-guide.md", *(p.relative_to(ROOT) for p in (ROOT / "docs/images").glob("*.svg"))):
        shutil.copy2(ROOT / doc, out / doc)
    print(shutil.make_archive(str(DIST / ("motionstage-cpp-%s-%s-%s" % (VERSION, SYSTEM, MACHINE))), "zip", DIST, out.name))


if __name__ == "__main__":
    sys.exit(main())
