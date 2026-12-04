"""Tests for link_audit.py link resolution.

Run: uv run --with pytest python -m pytest .claude/skills/audit-interlinking/tests
"""

import importlib.util
from pathlib import Path

import pytest

SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "link_audit.py"
spec = importlib.util.spec_from_file_location("link_audit", SCRIPT)
la = importlib.util.module_from_spec(spec)
spec.loader.exec_module(la)


def write(root: Path, rel: str, body: str, slug: str = None):
    p = root / rel
    p.parent.mkdir(parents=True, exist_ok=True)
    fm = f"---\nslug: {slug}\n---\n" if slug else "---\ntitle: x\n---\n"
    p.write_text(fm + body, encoding="utf-8")


@pytest.fixture
def site(tmp_path):
    learn = tmp_path / "learn"
    docs = tmp_path / "docs"
    write(learn, "index.md", "# Learn\n\n[Guides](./guides/index.md)\n")
    write(learn, "guides/index.mdx", "# Guides\n\n[Setup](./setup.md#install)\n")
    write(learn, "guides/setup.md", "# Setup\n\n[Worktrees](../concepts/worktrees.mdx)\n")
    write(learn, "concepts/worktrees.mdx", "# Worktrees\n", slug="/git-worktrees-for-ai")
    write(learn, "concepts/branches.md", "# Branches\n", slug="branching")
    write(
        learn,
        "concepts/links.md",
        "# Links\n\n"
        "[a](/learn/git-worktrees-for-ai/)\n"
        "[b](/learn/concepts/branching)\n"
        "[c](./branches.md)\n"
        "[d](branches.md#top)\n"
        "[e](./worktrees.mdx#why)\n"
        "[f](../guides/)\n"
        "[g](/learn/guides/setup/#install)\n"
        "[h](../../docs/intro.md)\n"
        "[i](/docs/)\n"
        "[broken](./does-not-exist.md)\n",
    )
    write(docs, "intro.md", "# Intro\n\n[Learn hub](../learn/index.md)\n")
    roots = {"learn": learn, "docs": docs}
    result = la.analyze(la.load_docs(roots), roots, 2, 8, 4)
    return result


def outbound(result, route):
    doc = next(d for d in result["docs"] if d.route == route)
    return {target: (r.route if r else None) for _, _, target, r, _ in doc.outbound}


def test_routes_honor_slug_and_index(site):
    routes = {d.route for d in site["docs"]}
    assert "/learn/git-worktrees-for-ai" in routes
    assert "/learn/concepts/branching" in routes
    assert "/learn/guides" in routes
    assert "/learn" in routes
    assert "/docs/intro" in routes


def test_links_resolve_to_target_route(site):
    links = outbound(site, "/learn/concepts/links")
    assert links == {
        "/learn/git-worktrees-for-ai/": "/learn/git-worktrees-for-ai",
        "/learn/concepts/branching": "/learn/concepts/branching",
        "./branches.md": "/learn/concepts/branching",
        "branches.md#top": "/learn/concepts/branching",
        "./worktrees.mdx#why": "/learn/git-worktrees-for-ai",
        "../guides/": "/learn/guides",
        "/learn/guides/setup/#install": "/learn/guides/setup",
        "../../docs/intro.md": "/docs/intro",
        "/docs/": None,  # no docs/index in fixture
        "./does-not-exist.md": None,
    }
    assert outbound(site, "/learn") == {"./guides/index.md": "/learn/guides"}
    assert outbound(site, "/learn/guides") == {"./setup.md#install": "/learn/guides/setup"}
    assert outbound(site, "/learn/guides/setup") == {
        "../concepts/worktrees.mdx": "/learn/git-worktrees-for-ai"
    }


def test_only_genuinely_broken_links_reported(site):
    broken = sorted(target for _, _, _, target in site["broken"])
    assert broken == ["./does-not-exist.md", "/docs/"]


def test_inbound_counts_follow_file_links(site):
    inbound = site["inbound_count"]
    assert inbound["/learn/git-worktrees-for-ai"] == 2  # links + setup
    assert inbound["/learn/guides/setup"] == 2  # guides index + links
    assert inbound["/learn"] == 1  # docs/intro
    orphans = {d.route for d in site["orphans"]}
    assert orphans == {"/learn/concepts/links"}
