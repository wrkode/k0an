#!/usr/bin/env python3
"""Validate the k0an bundle the image ships: seed documents, skills, plugins.

Checks only what Prism itself would reject or silently skip, plus k0an's own
conventions, so a broken bundle fails CI instead of loading half-way.
"""
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
errors: list[str] = []


def err(path: Path, msg: str) -> None:
    errors.append(f"{path.relative_to(ROOT)}: {msg}")


# --- seed --------------------------------------------------------------------
SEED_FILES = {"soulMd.md", "agentMd.md", "userMd.md", "heartbeatMd.md", "visionMd.md", "bootstrapMd.md"}
GUIDE_GATE_LIMIT = 8000  # the risk gate reads ~8,000 chars of the Agent Guide

seed = ROOT / "seed"
for f in sorted(seed.iterdir()) if seed.is_dir() else []:
    if f.name.startswith("."):
        continue
    if f.name not in SEED_FILES:
        err(f, f"not a seed document Prism reads (expected one of {sorted(SEED_FILES)})")
for name in ("soulMd.md", "agentMd.md", "heartbeatMd.md", "bootstrapMd.md"):
    if not (seed / name).is_file():
        err(seed / name, "missing")
guide = seed / "agentMd.md"
if guide.is_file() and len(guide.read_text()) > GUIDE_GATE_LIMIT:
    err(guide, f"{len(guide.read_text())} chars: over the risk gate's ~{GUIDE_GATE_LIMIT}; "
               "rules in the middle would not be read as policy")

# --- skills ------------------------------------------------------------------
NAME_RE = re.compile(r"^[a-z0-9]([a-z0-9-]{0,62}[a-z0-9])?$")
FRONT_RE = re.compile(r"\A---\n(.*?)\n---\n", re.S)


def frontmatter(text: str) -> dict[str, str]:
    m = FRONT_RE.match(text)
    if not m:
        return {}
    out: dict[str, str] = {}
    key = None
    for line in m.group(1).splitlines():
        km = re.match(r"^([A-Za-z_-]+):\s*(.*)$", line)
        if km:
            key = km.group(1)
            out[key] = km.group(2).strip().strip('"')
        elif key and line.startswith(" "):
            out[key] += " " + line.strip()
    return out


def check_skill(d: Path) -> None:
    md = d / "SKILL.md"
    if not md.is_file():
        err(d, "no SKILL.md")
        return
    fm = frontmatter(md.read_text())
    if not fm:
        err(md, "no YAML frontmatter")
        return
    if fm.get("name") != d.name:
        err(md, f"frontmatter name {fm.get('name')!r} must equal the folder name {d.name!r}")
    if not NAME_RE.match(d.name):
        err(d, "skill name must be lowercase letters, digits and '-'")
    desc = fm.get("description", "")
    if not desc:
        err(md, "description is required")
    elif len(desc) > 1024:
        err(md, f"description is {len(desc)} chars (max 1024)")
    for ref in re.findall(r"\]\(((?:references|scripts|assets)/[^)#]+)\)", md.read_text()):
        if not (d / ref).exists():
            err(md, f"links to missing {ref}")


skills = ROOT / "skills"
for d in sorted(p for p in skills.iterdir() if p.is_dir()) if skills.is_dir() else []:
    check_skill(d)

# --- plugins -----------------------------------------------------------------
PLUGIN_NAME_RE = re.compile(r"^[a-z0-9](?:[a-z0-9.-]{0,62}[a-z0-9])?$")
plugins = ROOT / "plugins"
for d in sorted(p for p in plugins.iterdir() if p.is_dir()) if plugins.is_dir() else []:
    pj = d / "plugin.json"
    if not pj.is_file():
        err(d, "no plugin.json")
        continue
    try:
        manifest = json.loads(pj.read_text())
    except json.JSONDecodeError as e:
        err(pj, f"invalid JSON: {e}")
        continue
    if not str(manifest.get("$schema", "")).startswith("https://agent-plugins.org/schemas/"):
        err(pj, "$schema must be an agent-plugins.org schema")
    if manifest.get("name") != d.name:
        err(pj, f"name {manifest.get('name')!r} must equal the folder name {d.name!r}")
    if not PLUGIN_NAME_RE.match(d.name) or "--" in d.name or ".." in d.name:
        err(d, "invalid plugin id")
    for extra in ("mcp.json", "hooks.json"):
        f = d / extra
        if f.is_file():
            try:
                json.loads(f.read_text())
            except json.JSONDecodeError as e:
                err(f, f"invalid JSON: {e}")
    for s in sorted(p for p in (d / "skills").iterdir() if p.is_dir()) if (d / "skills").is_dir() else []:
        check_skill(s)

if errors:
    print("bundle check failed:", file=sys.stderr)
    for e in errors:
        print(f"  {e}", file=sys.stderr)
    sys.exit(1)
print("bundle ok")
