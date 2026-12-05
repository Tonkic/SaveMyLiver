"""On-disk evidence context and memory schema; no store or backend dependencies."""

from typing import Literal

from pydantic import Field, model_validator

from savemyliver.catalog.manifest import StrictModel


class EvidenceContext(StrictModel):
    event_id: str | None = Field(default=None, pattern=r"^(zzz|ww|ef|hsr)\.[a-z0-9][a-z0-9-]*$")
    package_digest: str | None = Field(default=None, pattern=r"^[a-f0-9]{64}$")
    game_version: str | None = Field(default=None, min_length=1, max_length=128)
    resolution: list[int] | None = Field(default=None, min_length=2, max_length=2)

    @model_validator(mode="after")
    def coherent(self):
        if self.package_digest is not None and self.event_id is None:
            raise ValueError("package digest requires event identity")
        if self.resolution is not None and any(n <= 0 for n in self.resolution):
            raise ValueError("resolution must be positive")
        return self


class MemoryEntry(StrictModel):
    id: str = Field(pattern=r"^[a-f0-9]{32}$")
    kind: Literal["knowledge", "progress", "failure", "hypothesis", "next_step"]
    status: Literal["hypothesis", "observed", "supported", "refuted"]
    text: str = Field(min_length=1, max_length=8000)
    source: str = Field(min_length=1, max_length=2000)
    evidence_refs: list[str] = Field(default_factory=list, max_length=64)
    created_at: str
    updated_at: str

    @model_validator(mode="after")
    def evidence_required(self):
        if self.status != "hypothesis" and not self.evidence_refs:
            raise ValueError("observed/supported/refuted entries require evidence references")
        if len(self.evidence_refs) != len(set(self.evidence_refs)):
            raise ValueError("duplicate evidence references")
        return self


class MemoryDocument(StrictModel):
    schema_version: Literal[1] = 1
    context: EvidenceContext
    revision: int = Field(default=0, ge=0)
    entries: list[MemoryEntry] = Field(default_factory=list, max_length=1000)
    previous_entries: list[MemoryEntry] = Field(default_factory=list, max_length=1000)

    @model_validator(mode="after")
    def unique_entries(self):
        if len({entry.id for entry in self.entries}) != len(self.entries):
            raise ValueError("duplicate memory entry IDs")
        return self
