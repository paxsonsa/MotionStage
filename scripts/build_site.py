#!/usr/bin/env python3
"""Build the documentation site from the Markdown files.

    uv run --no-project --with markdown-it-py python scripts/build_site.py [--blender ../motionstage-blender]

Writes to dist/site/. Fails when a link leads nowhere.
"""
import argparse
import html
import pathlib
import re
import shutil
import struct
import sys

from markdown_it import MarkdownIt

ROOT = pathlib.Path(__file__).resolve().parent.parent
HUB, BLENDER = "https://github.com/paxsonsa/MotionStage", "https://github.com/paxsonsa/motionstage-blender"
PAGES = {  # group: (page, repository, file, name)
    "Guides": [("index", HUB, "README.md", "Overview"), ("filming", HUB, "docs/filming.md", "Filming"), ("blender", BLENDER, "README.md", "Blender add-on"),
               ("integration", HUB, "docs/dcc-guide.md", "Writing an integration"), ("hardware", HUB, "examples/hardware/README.md", "Connecting hardware")],
    "Reference": [("protocol", HUB, "PROTOCOL.md", "Protocol"), ("python", HUB, "python/README.md", "Python package")],
    "Project": [("hub-page", HUB, "docs/hub-page.md", "Hub page design"), ("releasing", HUB, "docs/releasing.md", "Releasing")],
}


def size(path):
    b = path.read_bytes()
    if b[:4] == b"\x89PNG":
        return struct.unpack(">II", b[16:24])
    if path.suffix == ".svg":
        return re.search(r'width="(\d+)" height="(\d+)"', b.decode()).groups()
    i = 2
    while b[i + 1] not in (0xC0, 0xC1, 0xC2):  # the JPEG segment with the size
        i += 2 + struct.unpack(">H", b[i + 2:i + 4])[0]
    h, w = struct.unpack(">HH", b[i + 5:i + 9])
    return w, h


class Site:
    def __init__(self, folders, out):
        self.folders, self.out = folders, out
        self.pages = {(repo, file): page for group in PAGES.values() for page, repo, file, _ in group if repo in folders}
        self.md = MarkdownIt("commonmark", {"html": True}).enable(["table", "strikethrough"])
        self.ids, self.links = set(), []

    def link(self, page, repo, file, href):
        """Links between documents become links between pages. Everything else leads to GitHub."""
        base, _, anchor = href.partition("#")
        for r in (HUB, BLENDER):
            if base.startswith(r + "/blob/main/") or base.startswith(r + "/tree/main/"):
                repo, path = r, base.split("/main/")[1]
                break
        else:
            if base == BLENDER:
                repo, path = BLENDER, "README.md"
            elif not base:
                path = file
            elif re.match(r"\w+:", base):
                return href
            else:
                at = self.folders[repo].resolve()
                target = (at / file).parent.joinpath(base).resolve()
                if not target.exists():
                    sys.exit("%s links to %s, which does not exist" % (file, base))
                path = target.relative_to(at).as_posix()
        to = self.pages.get((repo, path)) or self.pages.get((repo, path + "/README.md"))
        if to is None:
            return "%s/blob/main/%s" % (repo, path) + ("#" + anchor if anchor else "")
        if anchor:
            self.links.append((file, to, anchor))
        return ("" if to == page else to + ".html") + ("#" + anchor if anchor else "") or to + ".html"

    def image(self, repo, file, src, alt):
        path = (self.folders[repo] / file).parent.joinpath(src)
        name = ("blender-" if repo == BLENDER else "") + path.name
        shutil.copy2(path, self.out / "images" / name)
        w, h = size(path)
        tag = '<img src="images/%s" width="%s" height="%s" alt="%s">' % (name, w, h, html.escape(alt))
        if path.name == "icon.png":
            return tag.replace("<img", '<img class="icon"')
        return '<figure%s>%s</figure>' % (' class="drawing" tabindex="0"' if path.suffix == ".svg" else "", tag)

    def render(self, page, repo, file):
        """(html, [(id, heading)], first paragraph)"""
        tokens, seen, heads = self.md.parse((self.folders[repo] / file).read_text("utf-8")), {}, []
        about = next(re.sub(r"[*`]|\[|\]\([^)]*\)", "", b.content) for a, b in zip(tokens, tokens[1:]) if a.type == "paragraph_open" and b.content[0] not in "<!")
        for t, inside in zip(tokens, tokens[1:] + [None]):
            if t.type == "heading_open":
                text = "".join(c.content for c in inside.children if c.type in ("text", "code_inline"))
                anchor = re.sub(r"[^\w\- ]", "", text.lower()).replace(" ", "-")  # as GitHub does it
                seen[anchor] = seen.get(anchor, -1) + 1
                anchor += "-%d" % seen[anchor] if seen[anchor] else ""
                t.attrSet("id", anchor)
                self.ids.add((page, anchor))
                if t.tag == "h2":
                    heads.append((anchor, text))
            for c in t.children or []:
                if c.type == "link_open":
                    c.attrSet("href", self.link(page, repo, file, c.attrGet("href")))
        out = self.md.renderer.render(tokens, self.md.options, {})
        out = re.sub(r"<table>.*?</table>", lambda m: '<div class="wide">%s</div>' % m[0], out, flags=re.S)
        attr = lambda tag, name: html.unescape(re.search(name + r'="([^"]*)"', tag)[1])
        out = re.sub(r"(?:<p>\s*)?(<img[^>]*>)(?:\s*</p>)?", lambda m: self.image(repo, file, attr(m[1], "src"), attr(m[1], "alt")), out)
        out = re.sub(r"</figure>\s*<p><em>(.*?)</em></p>", r"<figcaption>\1</figcaption></figure>", out, flags=re.S)
        return out, heads, about

    def menu(self, current, heads):
        out = []
        for group, pages in PAGES.items():
            out.append("<p>%s</p>" % group)
            for page, repo, _, name in pages:
                if repo not in self.folders:
                    continue
                out.append('<a href="%s.html"%s>%s</a>' % (page, ' aria-current="page"' if page == current else "", name))
                if page == current and heads:
                    out.append('<div class="here">%s</div>' % "".join('<a href="#%s">%s</a>' % (i, html.escape(t)) for i, t in heads))
        return "\n".join(out)

    def build(self):
        shell = (ROOT / "docs/site.html").read_text("utf-8")
        for group in PAGES.values():
            for page, repo, file, name in group:
                if repo not in self.folders:
                    continue
                body, heads, about = self.render(page, repo, file)
                fill = {"title": "MotionStage" if page == "index" else name + " - MotionStage", "about": html.escape(about), "menu": self.menu(page, heads),
                        "name": name, "source": "%s/blob/main/%s" % (repo, file), "body": body}
                (self.out / (page + ".html")).write_text(re.sub(r"\{\{(\w+)\}\}", lambda m: fill[m[1]], shell), "utf-8")
        dead = [l for l in self.links if (l[1], l[2]) not in self.ids]
        if dead:
            sys.exit("\n".join("%s links to %s#%s, which does not exist" % l for l in dead))


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--blender", type=pathlib.Path, help="folder of the motionstage-blender repository, to include its page")
    a = ap.parse_args()
    out = ROOT / "dist/site"
    shutil.rmtree(out, ignore_errors=True)
    (out / "images").mkdir(parents=True)
    Site({HUB: ROOT, **({BLENDER: a.blender} if a.blender else {})}, out).build()
    print(out)


if __name__ == "__main__":
    main()
