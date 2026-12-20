"""Builds site/docs/ from docs/*.md: one page per file, with the sidebar, "on this page", previous and next,
and a search index. The Markdown stays the source, readable on GitHub as it is.

Run from the repository root: python3 site/build-docs.py   (needs: pip install markdown)
"""
import html, json, pathlib, re, shutil
import markdown

NAV = [
    ("Getting started", [("index", "Overview"), ("install", "Install"), ("getting-started", "Your first change")]),
    ("Concepts", [("concepts", "How mallee works")]),
    ("Use cases", [("fix-a-bug", "Fix a bug"), ("parallel-work", "Several things at once"), ("compare-agents", "Compare two agents"),
                   ("stacked-changes", "Stacked changes"), ("review-a-pull-request", "Review a pull request"),
                   ("dev-servers", "Keep a dev server running"), ("pick-up-later", "Pick up where you left off"),
                   ("work-on-a-server", "Work on a server")]),
    ("Guides", [("conversations", "Conversations"), ("worktrees", "Worktrees and stacks"), ("review", "Review"),
                ("jobs", "Jobs and popups"), ("remote", "Other machines"), ("customize", "Customize")]),
    ("Reference", [("keys", "Keys"), ("commands", "Commands"), ("files", "Files")]),
    ("Help", [("troubleshooting", "Troubleshooting")]),
]
PAGES = [(slug, title) for _, items in NAV for slug, title in items]
SRC, OUT = pathlib.Path("docs"), pathlib.Path("site/docs")
EDIT = "https://github.com/built-by-koalas/mallee/blob/main/docs/"

def url(slug): return "/docs/" if slug == "index" else f"/docs/{slug}/"

def links(body):
    # links between pages (concepts.md#x) and to the site's own files (../site/assets/…) as the site serves them
    body = re.sub(r'href="([a-z-]+)\.md(#[^"]*)?"', lambda m: f'href="{url(m[1])}{m[2] or ""}"', body)
    return body.replace('src="../site/', 'src="/')

def page(i, slug, title, body, toc):
    side = "".join(
        f'<p class="nav-group">{group}</p><ul>' + "".join(
            f'<li><a href="{url(s)}"{" aria-current=page" if s == slug else ""}>{t}</a></li>' for s, t in items) + "</ul>"
        for group, items in NAV)
    heads = "".join(f'<li><a href="#{t["id"]}">{t["name"]}</a></li>' for t in toc)
    prev = PAGES[i - 1] if i > 0 else None
    nxt = PAGES[i + 1] if i + 1 < len(PAGES) else None
    pager = (f'<a class="prev" href="{url(prev[0])}"><small>Previous</small>{prev[1]}</a>' if prev else "<span></span>") + \
            (f'<a class="next" href="{url(nxt[0])}"><small>Next</small>{nxt[1]}</a>' if nxt else "")
    return f"""<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{html.escape(title)} — mallee docs</title>
<link rel="icon" href="/assets/mallee-mark.svg">
<link rel="stylesheet" href="/assets/app.css">
</head>
<body class="page docs">
<header class="top"><nav class="row menu" aria-label="Site"><a class="brand" href="/"><img src="/assets/mallee-mark.svg" alt="" class="av-k"> mallee</a><span class="gap"></span><a class="acc" aria-current="page" href="/docs/">Docs</a><a href="/changelog/">Changelog</a><a href="https://github.com/built-by-koalas/mallee">GitHub</a></nav></header>
<div class="docs-grid">
<aside class="docs-nav" aria-label="Docs">
<input class="docs-search" type="search" placeholder="Search docs  /" aria-label="Search docs">
<ol class="docs-results" hidden></ol>
<nav>{side}</nav>
</aside>
<main class="docs-body">
{body}
<nav class="pager" aria-label="Pages">{pager}</nav>
<p class="fine"><a href="{EDIT}{slug}.md">Edit this page on GitHub</a></p>
</main>
<aside class="docs-toc" aria-label="On this page">{f'<p class="nav-group">On this page</p><ul>{heads}</ul>' if heads else ""}</aside>
</div>
<script src="/assets/docs.js" defer></script>
</body>
</html>
"""

def main():
    shutil.rmtree(OUT, ignore_errors=True)
    index = []
    for i, (slug, title) in enumerate(PAGES):
        md = markdown.Markdown(extensions=["tables", "fenced_code", "toc", "def_list", "attr_list"],
                               extension_configs={"toc": {"toc_depth": "2-3"}})
        body = links(md.convert((SRC / f"{slug}.md").read_text()))
        toc = [h for top in md.toc_tokens for h in ([top] if top["level"] > 1 else top["children"])]
        dest = OUT / ("" if slug == "index" else slug) / "index.html"
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_text(page(i, slug, title, body, toc))
        # one search entry per section: its heading, and its words without tags
        for part in re.split(r'(?=<h[23] id=")', body):
            m = re.match(r'<h[23] id="([^"]+)">(.*?)</h[23]>', part)
            text = re.sub(r"<[^>]+>", " ", part)
            index.append({"page": title, "title": html.unescape(re.sub(r"<[^>]+>", "", m[2])) if m else title,
                          "url": url(slug) + (f"#{m[1]}" if m else ""), "text": html.unescape(" ".join(text.split()))[:600]})
    (OUT / "search.json").write_text(json.dumps(index))
    print(f"{len(PAGES)} pages, {len(index)} search entries")

if __name__ == "__main__":
    main()
