"""Shared file contract for the Windows build's built-in companion."""

BUILTIN_PET_ID = "sml-mascot"
BUILTIN_PET_MOODS = ("idle", "running", "waiting", "thinking", "done", "error")
BUILTIN_PET_FILES = frozenset({"pet.json", *(f"{mood}.gif" for mood in BUILTIN_PET_MOODS)})
