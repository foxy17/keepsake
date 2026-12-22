"""MkDocs hook: the landing page is the site's home, and the guides index moves to /guide/."""
from pathlib import Path

from mkdocs.structure.files import File

LANDING = Path(__file__).parent / "landing"


def on_files(files, config):
    # Only the published address changes. The Markdown stays at docs/index.md for GitHub and the wiki.
    files.get_file_from_path("index.md").dest_uri = "guide/index.html"
    for path in sorted(LANDING.rglob("*")):
        if path.is_file():
            name = path.relative_to(LANDING).as_posix()
            files.append(File(name, str(LANDING), config.site_dir, config.use_directory_urls))
    return files


def on_serve(server, config, builder):
    server.watch(str(LANDING))
