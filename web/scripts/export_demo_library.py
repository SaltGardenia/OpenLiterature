#!/usr/bin/env python3
"""Export the OpenLiterature acceptance library into the web demo fixture.

The demo intentionally ships only rendered page previews and text layers, not
the original PDFs. Run this after the test library changes:

    python3 web/scripts/export_demo_library.py
"""

from __future__ import annotations

import json
import os
import re
import shutil
import sqlite3
import subprocess
import tempfile
import xml.etree.ElementTree as ET
from datetime import datetime, timezone
from pathlib import Path

LIBRARY = Path(os.environ.get("OPENLITERATURE_DEMO_LIBRARY", "~/Documents/OpenLiteratureTest")).expanduser()
WEB = Path(__file__).resolve().parents[1]
OUT_DATA = WEB / "src" / "demo" / "data" / "library.json"
OUT_PUBLIC = WEB / "public" / "library"

# These papers ship every page so the PDF and reading workspaces can demonstrate
# real page navigation and annotations.
FULL_PAPERS = {
    "vaswani-2017-attention-is-all-you-need",
    "dao-2022-flashattention-fast-and-memory-efficient-exact-attentio",
    "gu-2023-mamba-linear-time-sequence-modeling-with-selective-state",
}
PREVIEW_PAGES = 2
PAGE_WIDTH = 760
WEBP_QUALITY = 56

TYPE_LABELS = {
    "journalArticle": "期刊论文",
    "conferencePaper": "会议论文",
    "book": "图书",
    "bookSection": "图书章节",
    "thesis": "学位论文",
    "report": "报告",
    "preprint": "预印本",
    "webpage": "网页",
    "blogPost": "博客",
    "note": "笔记",
}


def run(args: list[str], **kwargs) -> subprocess.CompletedProcess:
    return subprocess.run(args, check=True, capture_output=True, **kwargs)


def page_count(pdf: Path) -> int:
    out = run(["pdfinfo", str(pdf)]).stdout.decode("utf-8", "replace")
    match = re.search(r"^Pages:\s+(\d+)", out, re.MULTILINE)
    return int(match.group(1)) if match else 0


def render_page(pdf: Path, page: int, target: Path) -> None:
    target.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        prefix = Path(tmp) / "page"
        run(
            [
                "pdftoppm",
                "-f",
                str(page),
                "-l",
                str(page),
                "-r",
                "120",
                "-png",
                "-singlefile",
                str(pdf),
                str(prefix),
            ]
        )
        png = prefix.with_suffix(".png")
        run(
            [
                "cwebp",
                "-quiet",
                "-q",
                str(WEBP_QUALITY),
                "-resize",
                str(PAGE_WIDTH),
                "0",
                str(png),
                "-o",
                str(target),
            ]
        )


def text_layer(pdf: Path, page: int, target: Path) -> None:
    with tempfile.TemporaryDirectory() as tmp:
        xml_path = Path(tmp) / "page.xml"
        run(
            [
                "pdftotext",
                "-f",
                str(page),
                "-l",
                str(page),
                "-bbox-layout",
                str(pdf),
                str(xml_path),
            ]
        )
        raw = xml_path.read_bytes()
        # pdftotext's bbox XML is not always well-formed: control characters
        # from math glyphs and bare ampersands are common in arXiv PDFs.
        raw = re.sub(rb"[\x00-\x08\x0b\x0c\x0e-\x1f]", b"", raw)
        raw = re.sub(
            rb"&(?!(?:amp|lt|gt|quot|apos|#\d+|#x[0-9a-fA-F]+);)", b"&amp;", raw
        )
        root = ET.fromstring(raw)
    ns = {"x": "http://www.w3.org/1999/xhtml"}
    page_node = root.find(".//x:page", ns)
    if page_node is None:
        page_node = root.find(".//page")
    if page_node is None:
        raise RuntimeError(f"no page node in {xml_path}")
    width = float(page_node.attrib["width"])
    height = float(page_node.attrib["height"])
    # One span per PDF line: enough for native text selection and compact
    # enough to lazy-load per page.
    lines: list[list] = []
    for line in page_node.iter():
        if not line.tag.endswith("line"):
            continue
        words = []
        previous_end = None
        for word in line.iter():
            if not word.tag.endswith("word"):
                continue
            text = "".join(word.itertext()).strip()
            if not text:
                continue
            x_min = float(word.attrib["xMin"])
            y_min = float(word.attrib["yMin"])
            x_max = float(word.attrib["xMax"])
            y_max = float(word.attrib["yMax"])
            if words and previous_end is not None:
                gap = x_min - previous_end
                if gap > max(0.6, (y_max - y_min) * 0.18):
                    words.append(" ")
            words.append(text)
            previous_end = x_max
        text = "".join(words).strip()
        if not text:
            continue
        lines.append(
            [
                round(float(line.attrib["xMin"]), 2),
                round(float(line.attrib["yMin"]), 2),
                round(float(line.attrib["xMax"]) - float(line.attrib["xMin"]), 2),
                round(float(line.attrib["yMax"]) - float(line.attrib["yMin"]), 2),
                text,
            ]
        )
    target.write_text(
        json.dumps(
            {"width": round(width, 2), "height": round(height, 2), "lines": lines},
            ensure_ascii=False,
            separators=(",", ":"),
        ),
        encoding="utf-8",
    )


def note_links(note: str) -> list[dict]:
    links = []
    seen = set()
    for match in re.finditer(r"\[\[items/([^/\]|]+)/notes?(?:\|([^\]]+))?\]\]", note):
        key = match.group(1)
        if key in seen:
            continue
        seen.add(key)
        links.append({"key": key, "label": (match.group(2) or key).strip()})
    return links


def main() -> None:
    if not (LIBRARY / "items").is_dir():
        raise SystemExit(f"test library not found: {LIBRARY}")
    OUT_DATA.parent.mkdir(parents=True, exist_ok=True)
    if OUT_PUBLIC.exists():
        shutil.rmtree(OUT_PUBLIC)

    db = sqlite3.connect(LIBRARY / "library.sqlite")
    db.row_factory = sqlite3.Row
    statuses = {}
    dates = {}
    for row in db.execute(
        "select i.key, i.dateAdded, i.dateModified, s.status from items i "
        "left join itemStatus s on s.itemID = i.itemID"
    ):
        if not row["key"] or row["key"].endswith("-pdf"):
            continue
        statuses[row["key"]] = row["status"] or "unmarked"
        dates[row["key"]] = {
            "added": row["dateAdded"] or "",
            "modified": row["dateModified"] or "",
        }
    db.close()

    items = []
    for folder in sorted((LIBRARY / "items").iterdir()):
        if not folder.is_dir() or not (folder / "metadata.json").is_file():
            continue
        meta = json.loads((folder / "metadata.json").read_text(encoding="utf-8"))
        key = meta["key"]
        note = (folder / "notes.md").read_text(encoding="utf-8") if (folder / "notes.md").exists() else ""
        pdf = folder / "paper.pdf"
        total_pages = page_count(pdf) if pdf.exists() else 0
        available = total_pages if key in FULL_PAPERS else min(PREVIEW_PAGES, total_pages)
        out_dir = OUT_PUBLIC / key
        pages = []
        for page in range(1, available + 1):
            image = out_dir / f"page-{page}.webp"
            layer = out_dir / f"page-{page}.json"
            render_page(pdf, page, image)
            text_layer(pdf, page, layer)
            pages.append(
                {
                    "image": f"./library/{key}/page-{page}.webp",
                    "text": f"./library/{key}/page-{page}.json",
                }
            )

        fields = meta.get("fields") or {}
        creators = [
            {"first": (creator.get("first") or "").strip(), "last": (creator.get("last") or "").strip()}
            for creator in meta.get("creators") or []
            if (creator.get("first") or "").strip() or (creator.get("last") or "").strip()
        ]
        files = []
        if (folder / "notes.md").exists():
            files.append({"name": "notes.md", "kind": "markdown", "size": (folder / "notes.md").stat().st_size})
        if pdf.exists():
            files.append({"name": "paper.pdf", "kind": "pdf", "size": pdf.stat().st_size})
        image_dir = folder / "images"
        if image_dir.is_dir():
            for image in sorted(image_dir.iterdir()):
                if image.is_file() and image.suffix.lower() in {".png", ".jpg", ".jpeg", ".webp", ".gif"}:
                    if image.name == "first-page.png":
                        # The first rendered PDF page already serves as this
                        # image's preview in the demo.
                        preview = pages[0]["image"] if pages else ""
                    else:
                        target = out_dir / f"asset-{image.name}"
                        run(["cwebp", "-quiet", "-q", "72", "-resize", "1000", "0", str(image), "-o", str(target)])
                        preview = f"./library/{key}/asset-{image.name}.webp"
                    files.append(
                        {
                            "name": f"images/{image.name}",
                            "kind": "image",
                            "size": image.stat().st_size,
                            "preview": preview,
                        }
                    )
        items.append(
            {
                "key": key,
                "id": len(items) + 1,
                "title": meta.get("title") or key,
                "type": meta.get("type") or "preprint",
                "typeLabel": TYPE_LABELS.get(meta.get("type"), meta.get("type") or "预印本"),
                "date": meta.get("date") or "",
                "year": (meta.get("date") or "")[:4],
                "publication": meta.get("publication") or "",
                "publisher": meta.get("publisher") or "",
                "volume": meta.get("volume") or "",
                "issue": meta.get("issue") or "",
                "pages": meta.get("pages") or "",
                "doi": meta.get("doi") or "",
                "url": meta.get("url") or "",
                "paperUrl": fields.get("paperUrl") or meta.get("url") or "",
                "codeUrl": fields.get("codeUrl") or fields.get("code") or "",
                "projectUrl": fields.get("projectUrl") or fields.get("project") or "",
                "abstract": meta.get("abstract_note") or "",
                "tags": meta.get("tags") or [],
                "creators": creators,
                "creatorCount": len(creators),
                "status": statuses.get(key, "unmarked"),
                "added": dates.get(key, {}).get("added", ""),
                "modified": dates.get(key, {}).get("modified", ""),
                "note": note,
                "noteSize": len(note),
                "links": note_links(note),
                "files": files,
                "pageCount": total_pages,
                "demoPages": len(pages),
                "previewPages": pages,
            }
        )

    by_key = {item["key"]: item for item in items}
    for item in items:
        resolved = []
        for link in item["links"]:
            target = by_key.get(link["key"])
            resolved.append(
                {
                    "key": link["key"],
                    "label": link["label"],
                    "title": target["title"] if target else link["label"],
                }
            )
        item["links"] = resolved
    for item in items:
        item["backlinks"] = [
            {"key": other["key"], "title": other["title"]}
            for other in items
            if any(link["key"] == item["key"] for link in other["links"])
        ]

    template_path = LIBRARY / "templates" / "模板.md"
    template = template_path.read_text(encoding="utf-8") if template_path.exists() else ""
    config = json.loads((LIBRARY / "config" / "config.json").read_text(encoding="utf-8"))
    agent = config.get("agent") or {}
    providers = []
    for provider in agent.get("providers") or []:
        providers.append(
            {
                "id": provider.get("id") or provider.get("name") or "provider",
                "name": provider.get("name") or "Provider",
                "models": provider.get("models") or [],
                "enabled": provider.get("enabled", True),
                "baseUrl": provider.get("base_url") or "",
            }
        )

    payload = {
        "version": 1,
        "source": "OpenLiteratureTest",
        "generatedAt": datetime.now(timezone.utc).isoformat(),
        "libraryPath": "~/Documents/OpenLiteratureTest",
        "workspaceId": config.get("workspace_id") or "",
        "providers": providers,
        "activeProvider": agent.get("active_provider") or "",
        "activeModel": agent.get("active_model") or "",
        "maxSteps": agent.get("max_steps") or 40,
        "mcpServers": agent.get("mcp_servers") or [],
        "sync": config.get("sync") or {},
        "ui": config.get("ui") or {},
        "defaultTemplate": "templates/模板.md",
        "templates": [
            {
                "name": template_path.name,
                "path": "templates/模板.md",
                "content": template,
                "default": True,
            }
        ]
        if template
        else [],
        "items": items,
    }
    OUT_DATA.write_text(json.dumps(payload, ensure_ascii=False, indent=2), encoding="utf-8")
    total_bytes = sum(p.stat().st_size for p in OUT_PUBLIC.rglob("*") if p.is_file())
    print(f"items={len(items)} pages={sum(i['demoPages'] for i in items)} assets={total_bytes / 1e6:.1f} MB")


if __name__ == "__main__":
    main()
