"""Format GitHub's generated release notes without publishing anything."""
import os
import re
import subprocess
from collections import defaultdict

TOPICS = [
    ("🛠️ Fixes", r"\b(fix(es|ed)?|bug|regression|hotfix)\b"),
    ("🔐 Privacy and access", r"privacy|security|password|permission|revok|gps"),
    ("⚡ Performance", r"performance|faster|speed|memory|optimi"),
    ("☁️ Photo sources", r"google drive|rclone|\bimports?\b"),
    ("🤳 Face search", r"selfie|face search|face match|recognition"),
    ("📱 Mobile", r"mobile|phone|android|ios|swipe"),
    ("📤 Guest uploads", r"upload"),
    ("📥 Downloads", r"download|\bzip\b"),
    ("💌 Invitations", r"invit|reminder|\bqr\b"),
    ("🖥️ Hosting", r"linux|windows|docker|vps|server|hosting|tunnel"),
    ("⚙️ Settings", r"settings|configuration"),
    ("📸 Galleries", r"gallery|galleries|photo|album|highlight|sharing"),
    ("📚 Guides", r"documentation|\bdocs?\b|guide|readme"),
]


def topic(title, labels):
    for text in (labels, title):
        for heading, pattern in TOPICS:
            if re.search(pattern, text, re.I):
                return heading
    return "✨ Other changes"


def format_notes(repo, tag, notes, get_labels):
    groups = defaultdict(list)
    rest = []
    for line in notes.splitlines():
        match = re.fullmatch(r"[*-] (.+) by (@\S+) in https://github\.com/"
                             + re.escape(repo) + r"/pull/(\d+)", line)
        if not match:
            rest.append(line)
            continue
        title, author, number = match.groups()
        heading = topic(title, get_labels(number))
        groups[heading].append(f"- **{title}** by {author} in [#{number}](https://github.com/{repo}/pull/{number})")

    sections = []
    if groups:
        rest = [line for line in rest if line != "## What's Changed"]
        for heading, items in groups.items():
            sections.append(f"## {heading}\n\n" + "\n".join(items))
    if extra := "\n".join(rest).strip():
        sections.append(extra.replace("## New Contributors", "## 👋 New contributors"))

    base = f"https://github.com/{repo}"
    guide = f"{base}/blob/{tag}/docs/guide"
    files = f"{base}/releases/download/{tag}/keepsake-{tag}"
    sections.append(f"""## 📦 Install or update

Back up your data folder before updating. On Windows, quit Keepsake from the tray first.

- 🪟 **Windows** · [Standalone EXE]({files}-windows-x64.exe) · [ZIP with tools]({files}-windows-x64.zip)
- 🐧 **Linux** · [Server archive]({files}-server.tar.gz) · [VPS setup guide]({guide}/docker-and-vps.md)
- 🐳 **Docker** · `docker pull ghcr.io/{repo.lower()}:{tag.removeprefix('v')}` (AMD64 and ARM64)

[Checksums]({base}/releases/download/{tag}/SHA256SUMS.txt) · [Face recognition model terms]({guide}/model-licence.md) · [Roadmap]({base}/issues/25)""")
    return "\n\n".join(sections)


if __name__ == "__main__":
    repo = os.environ["GITHUB_REPOSITORY"]
    tag = os.environ["GITHUB_REF_NAME"]

    def labels(number):
        # Optional metadata must never block publishing.
        result = subprocess.run(
            ["gh", "api", f"repos/{repo}/pulls/{number}", "--jq", ".labels[].name"],
            stdout=subprocess.PIPE, encoding="utf-8",
        )
        return result.stdout if result.returncode == 0 else ""

    notes = subprocess.check_output(
        ["gh", "api", f"repos/{repo}/releases/generate-notes", "-f", f"tag_name={tag}", "--jq", ".body"],
        encoding="utf-8",
    )
    print(format_notes(repo, tag, notes, labels))
