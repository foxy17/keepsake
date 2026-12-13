"""Build a GitHub wiki from the same navigation and Markdown used by MkDocs."""
import posixpath
import re
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile

import yaml

ROOT = Path(__file__).resolve().parents[1]
DOCS = ROOT / "docs"
CONFIG = yaml.safe_load((ROOT / "mkdocs.yml").read_text(encoding="utf8"))
WIKI = CONFIG["repo_url"] + "/wiki/"
LINK = re.compile(r"\]\(([^():\s]+\.md|llms\.txt)(#[^()\s]+)?\)")


def pages(nav):
    for entry in nav:
        title, value = next(iter(entry.items()))
        if isinstance(value, list):
            yield title, None
            yield from pages(value)
        else:
            yield title, value


def main():
    nav = list(pages(CONFIG["nav"]))
    names = {source: Path(source).stem.capitalize() for _, source in nav if source}
    names.update({"index.md": "Home", "guide/faq.md": "FAQ"})
    if len(set(names.values())) != len(names):
        raise ValueError("Two guides have the same wiki filename")

    index = (DOCS / "llms.txt").read_text(encoding="utf8")
    listed = set(re.findall(r"/main/docs/([^()\s]+\.md)\)", index))
    if listed != set(names):
        raise ValueError(f"Update docs/llms.txt for {sorted(listed ^ set(names))}")

    sidebar = []
    files = {}
    for title, source in nav:
        if not source:
            sidebar.append(f"\n**{title}**\n")
            continue
        sidebar.append(f"- [{title}]({WIKI}{names[source]})")

        def wiki_link(match):
            target = posixpath.normpath(posixpath.join(posixpath.dirname(source), match[1]))
            if target == "llms.txt":
                return f"]({CONFIG['repo_url']}/blob/main/docs/llms.txt)"
            if target not in names:
                raise ValueError(f"Broken wiki link in {source}: {target}")
            return f"]({WIKI}{names[target]}{match[2] or ''})"

        text = (DOCS / source).read_text(encoding="utf8")
        files[names[source]] = LINK.sub(wiki_link, text)

    files["_Sidebar"] = "\n".join(sidebar) + "\n"
    output = ROOT / "dist" / "keepsake-wiki.zip"
    output.parent.mkdir(exist_ok=True)
    with ZipFile(output, "w", ZIP_DEFLATED) as archive:
        for name, text in files.items():
            archive.writestr(name + ".md", text)
    print(f"Built {len(names)} pages and sidebar in {output}")


if __name__ == "__main__":
    main()
