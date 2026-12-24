"""MkDocs hook: the landing page is the site's home, and the guides index moves to /guide/.

It also adds what search engines and assistants read: titles, descriptions, dates, structured data and llms-full.txt.
"""
import json
import re
import subprocess
from datetime import date
from html import unescape
from pathlib import Path

from jinja2 import Environment, FileSystemLoader, ChainableUndefined
from mkdocs.exceptions import PluginError
from mkdocs.structure.files import File

ROOT = Path(__file__).resolve().parents[1]
LANDING = ROOT / "docs-site" / "landing"
HOME = ROOT / "docs-site" / "home" / "dist"  # built with npm run build in docs-site/home
PAGES = ROOT / "docs-site" / "pages"
SITE_PAGES = {"features": "features/", "open-source": "open-source/"}  # template: address
PAGE_SOURCES = {"docs-site/home/index.html": ""} | {f"docs-site/pages/{name}.html": address for name, address in SITE_PAGES.items()}
STYLES = ["style", "host", "toolbox", "own", "pages"]  # served as one file, site.css
PLAIN_PAGES = {"index.md", "privacy.md", "roadmap.md"}  # not how-to or reference articles
AUTHOR = {"@type": "Person", "name": "Arnav Chauhan", "url": "https://github.com/foxy17"}
sources = {}  # Markdown by page, for llms-full.txt


def git_dates():
    """The first and latest commit day of each file, as {path: (first, latest)}."""
    log = subprocess.run(
        ["git", "-c", "core.quotepath=off", "log", "--format=@%cs", "--name-only", "--", "docs", "docs-site/pages", "docs-site/home/index.html"],
        cwd=ROOT, capture_output=True, encoding="utf8",
    ).stdout
    dates, day = {}, None
    for line in log.splitlines():
        if line.startswith("@"):
            day = line[1:]
        elif line:
            dates[line] = (day, dates[line][1] if line in dates else day)
    return dates


def on_config(config):
    sources.clear()
    config.extra["dates"] = dates = git_dates()
    today = date.today().isoformat()
    config.extra["site_pages"] = [
        (config.site_url + address, dates.get(source, (today, today))[1]) for source, address in PAGE_SOURCES.items()
    ]
    return config


def on_files(files, config):
    # Only the published address changes. The Markdown stays at docs/index.md for GitHub and the wiki.
    files.get_file_from_path("index.md").dest_uri = "guide/index.html"
    if not (HOME / "index.html").exists():
        raise PluginError("Build the home page first: npm ci && npm run build in docs-site/home")
    folders = {}  # The home page's files win where both folders have one.
    for folder in (LANDING, HOME):
        for path in sorted(folder.rglob("*")):
            if path.is_file():
                folders[path.relative_to(folder).as_posix()] = folder
    for name, folder in folders.items():
        if name.removesuffix(".css") not in STYLES:
            files.append(File(name, str(folder), config.site_dir, config.use_directory_urls))
    css = "\n".join((LANDING / f"{name}.css").read_text(encoding="utf8") for name in STYLES)
    files.append(File.generated(config, "site.css", content=css))
    templates = Environment(loader=FileSystemLoader(PAGES), undefined=ChainableUndefined, autoescape=False)
    for name, path in SITE_PAGES.items():
        html = templates.get_template(f"{name}.html").render(
            home=config.site_url, url=config.site_url + path, here=path, root="../" if path else "")
        files.append(File.generated(config, f"{path}index.html", content=html))
    return files


def on_page_markdown(markdown, page, config, files):
    source = page.file.src_uri
    title, description = config.extra["seo"].get(source, ("", ""))
    if not title or not description:
        raise PluginError(f"Add a search title and description for {source} under extra.seo in mkdocs.yml")
    if len(title) > 60 or not 70 <= len(description) <= 160:
        raise PluginError(f"{source}: the title is {len(title)} characters (60 at most), the description {len(description)} (70 to 160)")
    today = date.today().isoformat()
    page.meta["title_tag"], page.meta["description"] = title, description
    page.meta["published"], page.update_date = config.extra["dates"].get(f"docs/{source}", (today, today))
    sources[source] = (page.canonical_url, markdown)


def questions(html):
    """The question headings and their answers on the FAQ page."""
    found = []
    for heading, answer in re.findall(r"<h3[^>]*>(.*?)</h3>(.*?)(?=<h[23]|\Z)", html, re.S):
        text = lambda part: " ".join(unescape(re.sub(r"<[^>]+>", " ", part)).split())
        found.append({"@type": "Question", "name": text(heading), "acceptedAnswer": {"@type": "Answer", "text": re.sub(r" ([.,;:?])", r"\1", text(answer))}})
    return found


def guide_body(html):
    """Add scrolling frames to the rendered guide only, leaving search and FAQ data alone."""
    def format_block(match):
        if match[1]:
            # Break prose paths at directory boundaries without changing the copy.
            path = re.sub(r"([/\\])(?=\w)", r"\1<wbr>", match[1])
            return f"<code>{path}</code>"

        table = match[0]
        if "<th>Feature</th>" in table:
            table = re.sub(r"<tr>\n<td>(.*?)</td>", r'<tr>\n<th scope="row">\1</th>', table)
        # Commands can wrap between arguments, never inside a flag or path.
        table = re.sub(r"<code>([^<]+)</code>",
                       lambda m: "<code>" + re.sub(r"\S+", r"<span>\g<0></span>", m[1]) + "</code>", table)
        table = re.sub(r"<td>((?:<strong>)?\d[\d., –%]*(?:</strong>)?(?: ms| photos/s)?)</td>",
                       r'<td class="number">\1</td>', table)
        return '<div class="frame" tabindex="0" role="region" aria-label="Table">' + table + '</div>'

    html = re.sub(r"<table>.*?</table>|(?<!<pre>)<code>([^<\n]{20,})</code>", format_block, html, flags=re.S)
    return html.replace("<pre>", '<pre tabindex="0">')


def on_page_context(context, page, config, nav):
    home, url = config.site_url, page.canonical_url
    crumbs = [("Keepsake", home), ("Guides", home + "guide/")]
    if page.file.src_uri != "index.md":
        crumbs.append((page.title, url))
    faq = page.file.src_uri == "guide/faq.md"
    article = {
        "@type": "FAQPage" if faq else "WebPage" if page.file.src_uri in PLAIN_PAGES else "TechArticle",
        "@id": url,
        "url": url,
        "headline": page.meta["title_tag"],
        "description": page.meta["description"],
        "image": home + "img/share.jpg",
        "inLanguage": "en",
        "datePublished": page.meta["published"],
        "dateModified": page.update_date,
        "author": AUTHOR,
        "isPartOf": {"@id": home + "#website"},
        "about": {"@id": home + "#app"},
    }
    if faq:
        article["mainEntity"] = questions(page.content)
    trail = {"@type": "BreadcrumbList", "itemListElement": [
        {"@type": "ListItem", "position": i, "name": name, "item": link} for i, (name, link) in enumerate(crumbs, 1)
    ]}
    data = json.dumps({"@context": "https://schema.org", "@graph": [article, trail]}, ensure_ascii=False)
    context["structured_data"] = data.replace("<", "\\u003c")
    day = date.fromisoformat(page.update_date)
    context["updated"] = f"{day.day} {day:%B %Y}"
    heading, _, body = page.content.partition("</h1>")
    context["heading"] = heading + "</h1>"
    if page.file.src_uri != "index.md" and body.lstrip().startswith("<p><a "):
        intro, _, body = body.lstrip()[3:].partition("</p>")
        links = intro.split(" · ")
        context["related"] = [item for item in links if item.startswith("<a ")]
        context["review"] = [item for item in links if not item.startswith("<a ")]
    context["guide_body"] = guide_body(body)
    return context


def on_post_build(config):
    # The short index is docs/llms.txt. This is every guide in one file.
    intro = (ROOT / "docs" / "llms.txt").read_text(encoding="utf8").split("\n## ")[0].strip()
    guides = [f"<!-- {url} -->\n\n{text.strip()}" for url, text in sources.values()]
    Path(config.site_dir, "llms-full.txt").write_text("\n\n---\n\n".join([intro, *guides]) + "\n", encoding="utf8")


def on_serve(server, config, builder):
    server.watch(str(LANDING))
    server.watch(str(HOME))
    server.watch(str(PAGES))
