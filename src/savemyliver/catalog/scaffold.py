"""Create a draft activity package ready for graph + micro-skill evolution."""

import yaml

from savemyliver.catalog.layout import event_pack_dir
from savemyliver.catalog.manifest import EventManifest


def scaffold(root, game, slug, name):
    data = {
        "id": f"{game}.{slug}",
        "game": game,
        "name": name,
        "gameplay": "unknown",
        "version": "0.1.0",
        "status": "draft",
        "compatibility": {"resolution": [1920, 1080], "game_version": "unknown"},
        "execution": {"preferred_backend": "savemyliver", "supported_backends": ["savemyliver"]},
        "entrypoints": {"savemyliver": {"type": "graph", "path": "graph.yaml"}},
        "verification": {"required_scene": "replace_with_observed_goal", "fresh_screenshot": True},
        "limits": {"max_retries": 0, "timeout_seconds": 120, "max_actions": 40},
    }
    EventManifest.model_validate(data)
    target = event_pack_dir(root, game, slug)
    if target.exists():
        raise FileExistsError(f"event package already exists: {game}.{slug}")
    target.mkdir(parents=True, exist_ok=False)
    (target / "skills").mkdir()
    (target / "templates").mkdir()
    (target / "references").mkdir()
    (target / "event.yaml").write_text(
        yaml.safe_dump(data, allow_unicode=True, sort_keys=False), encoding="utf-8"
    )
    graph = {
        "entry": "start",
        "max_steps": 40,
        "stall_polls": 5,
        "step_interval_ms": 250,
        "max_unchanged_actions": 3,
        "nodes": {
            "start": {
                "match": {"template": "entry_anchor", "search_xywh": [0, 0, 1920, 1080], "threshold": 0.92},
                "action": {"kind": "click_match"},
                "next": ["complete"],
            },
            "complete": {
                "match": {"template": "complete_anchor", "search_xywh": [0, 0, 1920, 1080], "threshold": 0.92},
                "action": {"kind": "none"},
                "terminal": True,
            },
        },
    }
    (target / "graph.yaml").write_text(
        yaml.safe_dump(graph, allow_unicode=True, sort_keys=False), encoding="utf-8"
    )
    frontmatter = yaml.safe_dump({"name": slug, "description": name}, allow_unicode=True)
    (target / "SKILL.md").write_text(
        f"---\n{frontmatter}---\n\n记录活动入口、状态节点、微技能算子与异常处理经验。\n"
        "模板保存在 `templates/`，反思经验保存在 `references/reflections.jsonl`。\n",
        encoding="utf-8",
    )
    (target / "references" / "rules.md").write_text(
        "# 探索记录\n\n来源与截图：待观察\n\n规则：未知\n\n成功条件：未知\n\n失败与恢复：未知\n",
        encoding="utf-8",
    )
    return {"path": str(target.resolve()), "status": "draft"}
