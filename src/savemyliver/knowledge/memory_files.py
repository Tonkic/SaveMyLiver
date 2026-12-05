"""Locate versioned working memory and discover evidence it still references."""

from .records import MemoryDocument
from .storage import read_json, safe_path

_DOCUMENT = "memory.json"


def memory_root(project, *namespace):
    return safe_path(project, "data", "event_memory", *namespace)


def document_path(event_root, digest):
    return safe_path(event_root, digest, _DOCUMENT)


def available_digests(event_root):
    return sorted(path.parent.name for path in event_root.glob(f"*/{_DOCUMENT}"))


def load_document(path):
    return MemoryDocument.model_validate(read_json(path))


def referenced_evidence_runs(project):
    """Include earlier revisions; propagate invalid documents rather than guessing."""
    root = memory_root(project)
    protected = set()
    for file in root.glob(f"*/*/*/{_DOCUMENT}"):
        path = safe_path(root, file.relative_to(root))
        memory = load_document(path)
        for entry in memory.entries + memory.previous_entries:
            protected.update(ref.split("/")[0] for ref in entry.evidence_refs)
    return protected
