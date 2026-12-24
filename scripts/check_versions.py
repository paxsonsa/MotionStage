#!/usr/bin/env python3
"""Every part says the same version, and it is the one in the tag if you name one: scripts/check_versions.py v3.1.0"""
import re
import sys

from common import ROOT, VERSION

PLACES = {
    "python/pyproject.toml": r'^version = "(.+)"',
    "python/motionstage/__init__.py": r'^__version__ = "(.+)"',
    "cpp/CMakeLists.txt": r"^project\(motionstage VERSION (\S+)",
}
wrong = ["%s says %s" % (f, v) for f, r in PLACES.items() if (v := re.search(r, (ROOT / f).read_text(), re.M).group(1)) != VERSION]
if len(sys.argv) > 1 and sys.argv[1] != "v" + VERSION:
    wrong.append("the tag says %s" % sys.argv[1])
sys.exit("The hub is %s, but %s" % (VERSION, ", ".join(wrong)) if wrong else 0)
