"""Check the copyable starter files and links from the adoption FAQ and index."""

import json
import re
from pathlib import Path
from urllib.parse import unquote, urlsplit

import pytest
import yaml


ROOT = Path(__file__).resolve().parents[1]
REPO_LINK = re.compile(r"https://github\.com/mumei-lang/mumei/(?:blob|tree)/develop/")


def test_verify_workflow_template_parses():
    workflow = yaml.safe_load(
        (ROOT / "templates/github-actions/verify.yml").read_text(encoding="utf-8")
    )
    assert workflow["jobs"]["verify"]["steps"]


def test_devcontainer_template_parses():
    devcontainer = json.loads(
        (ROOT / "templates/.devcontainer/devcontainer.json").read_text(encoding="utf-8")
    )
    assert devcontainer["image"]
    assert devcontainer["postCreateCommand"]


@pytest.mark.parametrize("doc", ["docs/README.md", "docs/TROUBLESHOOTING.md"])
def test_internal_doc_links_resolve(doc):
    source = ROOT / doc
    for link in re.findall(r"\]\(([^)\s]+)\)", source.read_text(encoding="utf-8")):
        local = REPO_LINK.match(link)
        target = urlsplit(link[local.end():] if local else link)
        if target.scheme or target.netloc:
            continue

        base = ROOT if local else source.parent
        path = base / unquote(target.path) if target.path else source
        assert path.exists(), f"{doc}: missing target {link}"
        if target.fragment and path.suffix == ".md":
            headings = re.findall(
                r"^#{1,6}\s+(.+)$", path.read_text(encoding="utf-8"), re.MULTILINE
            )
            anchors = {
                re.sub(r"[^\w -]", "", heading.lower()).replace(" ", "-")
                for heading in headings
            }
            assert unquote(target.fragment) in anchors, f"{doc}: missing anchor {link}"
