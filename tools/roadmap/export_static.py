"""Export the public goal DAG, approved prompts and separate DDD overview."""
import argparse
import copy
import json
import re
import shutil
from pathlib import Path

from record import SENSITIVE
from seed import initial
from architecture import layered_graph
from server import ASSETS, Archive, HERE, STATUSES, archive_path, check, git, validate

REPO_URL = 'https://github.com/Tonkic/SaveMyLiver'
STATIC_ASSETS = {url[1:]: HERE / name for url, (name, _) in ASSETS.items() if url != '/'}
PUBLIC_PATH = HERE / 'public.json'
MAX_COMMITS = 200
LOCAL_PATH = re.compile(r'tools[/\\]+promo(?:[/\\]+|$)', re.I)

EXTRA_SECRET = re.compile(
    r'\b(?:AIza[0-9A-Za-z_-]{20,}|xox[baprs]-[0-9A-Za-z-]{10,}|glpat-[0-9A-Za-z_-]{12,})\b'
    r'|(?:[A-Za-z]:[\\/]+Users[\\/]+|/(?:Users|home)/)[A-Za-z0-9._-]+'
    r'|(?<!\d)1[3-9]\d{9}(?!\d)',
    re.I,
)
EMAIL_RE = re.compile(r'[A-Za-z0-9._%+-]+@([A-Za-z0-9.-]+\.[A-Za-z]{2,})')
ALLOWED_PUBLIC_EMAILS = {'savemyliver@163.com'}
ALLOWED_EMAIL_DOMAINS = {'example.com', 'example.org', 'example.invalid', 'users.noreply.github.com'}


def contains_public_forbidden(text: str) -> str | None:
    if not text:
        return None
    if LOCAL_PATH.search(text):
        return '包含仅限本机的工程路径'
    if SENSITIVE.search(text):
        return '疑似包含密钥、凭据、系统指令或敏感赋值'
    if EXTRA_SECRET.search(text):
        return '疑似包含令牌、本机用户路径或手机号'
    for m in EMAIL_RE.finditer(text):
        addr = m.group(0).lower()
        domain = m.group(1).lower()
        if addr not in ALLOWED_PUBLIC_EMAILS and domain not in ALLOWED_EMAIL_DOMAINS:
            return f'疑似包含个人邮箱（{domain}）'
    return None


def validate_public(data: dict) -> None:
    validate(data)
    check(not any(p.get('private') for p in data['prompts']), '禁止导出私有记录')
    check(not contains_public_forbidden(json.dumps(data, ensure_ascii=False)), '公开档案含敏感信息')
    for g in data.get('goals', []):
        for field in ('title', 'feature', 'note', 'evidence'):
            reason = contains_public_forbidden(g.get(field, ''))
            check(reason is None, f"公开路线图目标 {g.get('id')} 含禁止内容：{reason}")
        for r in g.get('reviews', []):
            for field in ('title', 'note', 'evidence'):
                reason = contains_public_forbidden(r.get(field, ''))
                check(reason is None, f"公开路线图复核项含禁止内容：{reason}")
    for p in data.get('prompts', []):
        for field in ('text', 'note', 'agent', 'model'):
            reason = contains_public_forbidden(p.get(field, ''))
            check(reason is None, f"公开提示词 {p.get('id')} 含禁止内容：{reason}")


def merge_public_data(base: dict, public: dict | None) -> dict:
    merged = copy.deepcopy(base)
    if not public:
        return merged

    mod_by_id = {m['id']: m for m in merged['modules']}
    for m in public.get('modules', []):
        if m['id'] in mod_by_id:
            existing = mod_by_id[m['id']]
            files = list(dict.fromkeys([*existing['files'], *m.get('files', [])]))
            existing['files'] = files
        else:
            item = copy.deepcopy(m)
            merged['modules'].append(item)
            mod_by_id[item['id']] = item

    goal_by_id = {g['id']: g for g in merged['goals']}
    for g in public.get('goals', []):
        if g['id'] in goal_by_id:
            target = goal_by_id[g['id']]
            for key in ('status', 'evidence', 'note', 'feature'):
                val = g.get(key, '')
                if isinstance(val, str) and val.strip():
                    target[key] = val
            if g.get('reviews'):
                by_title = {r['title']: idx for idx, r in enumerate(target.get('reviews', []))}
                for rev in g['reviews']:
                    t = rev['title']
                    if t in by_title:
                        cur = target['reviews'][by_title[t]]
                        if rev.get('evidence', '').strip() and not cur.get('evidence', '').strip():
                            target['reviews'][by_title[t]] = copy.deepcopy(rev)
                    else:
                        by_title[t] = len(target.setdefault('reviews', []))
                        target['reviews'].append(copy.deepcopy(rev))
            for dep in g.get('deps', []):
                if dep not in target['deps']:
                    target['deps'].append(dep)
            for mid in g.get('modules', []):
                if mid in mod_by_id and mid not in target['modules']:
                    target['modules'].append(mid)
        else:
            item = copy.deepcopy(g)
            merged['goals'].append(item)
            goal_by_id[item['id']] = item

    seen_prompts = {p['id'] for p in merged['prompts']}
    for p in public.get('prompts', []):
        if p['id'] not in seen_prompts and p.get('goal') in goal_by_id:
            merged['prompts'].append(copy.deepcopy(p))
            seen_prompts.add(p['id'])

    merged['prompts'].sort(
        key=lambda p: (p.get('capturedAt') or p.get('date') or '', p['id']),
        reverse=True,
    )
    return merged


def load_public_snapshot(public_path: Path | None = PUBLIC_PATH) -> dict:
    base = initial()
    public = None
    if public_path is not None and public_path.is_file():
        public = json.loads(public_path.read_text(encoding='utf-8'))
    merged = merge_public_data(base, public)
    validate_public(merged)
    return merged


def sanitize_for_public(data: dict) -> tuple[dict, list[str]]:
    """Return a clean public snapshot (seed + safe custom goals/prompts) and skipped reasons."""
    skipped: list[str] = []
    base = initial()
    base_goal_ids = {g['id'] for g in base['goals']}
    base_mod_ids = {m['id'] for m in base['modules']}

    hidden_modules = set()
    safe_goals = []
    kept_goal_ids = set(base_goal_ids)
    for g in data.get('goals', []):
        owners = [p for p in data['prompts'] if p['goal'] == g['id']]
        if owners and all(p.get('private') for p in owners) and g['id'] not in base_goal_ids:
            hidden_modules.update(g['modules'])
            continue
        bad = next(
            (r for f in ('title', 'feature', 'note', 'evidence') if (r := contains_public_forbidden(g.get(f, '')))),
            None,
        )
        if bad:
            skipped.append(f"goal:{g.get('id')} ({bad})")
            continue
        clean_reviews = []
        for rev in g.get('reviews', []):
            rbad = next(
                (r for f in ('title', 'note', 'evidence') if (r := contains_public_forbidden(rev.get(f, '')))),
                None,
            )
            if rbad:
                skipped.append(f"review:{g.get('id')}/{rev.get('title')} ({rbad})")
            else:
                clean_reviews.append(copy.deepcopy(rev))
        item = copy.deepcopy(g)
        item['reviews'] = clean_reviews
        if g['id'] not in base_goal_ids or g.get('evidence', '').strip() or clean_reviews:
            safe_goals.append(item)
            kept_goal_ids.add(g['id'])

    shared_modules = {mid for g in safe_goals for mid in g['modules']}
    excluded_modules = base_mod_ids | (hidden_modules - shared_modules)
    safe_modules = [copy.deepcopy(m) for m in data['modules'] if m['id'] not in excluded_modules]

    safe_prompts = []
    for p in data.get('prompts', []):
        if p.get('private'):
            continue
        if p.get('goal') not in kept_goal_ids:
            continue
        bad = next(
            (r for f in ('text', 'note', 'agent', 'model') if (r := contains_public_forbidden(p.get(f, '')))),
            None,
        )
        if bad:
            skipped.append(f"prompt:{p.get('id', '')[:8]} ({bad})")
            continue
        safe_prompts.append(copy.deepcopy(p))

    for g in safe_goals:
        g['deps'] = [key for key in g['deps'] if key in kept_goal_ids]
    for p in safe_prompts:
        if 'related' in p:
            p['related'] = [key for key in p['related'] if key in kept_goal_ids]
    safe_prompts.sort(
        key=lambda p: (p.get('capturedAt') or p.get('date') or '', p['id']),
        reverse=True,
    )
    payload = {
        'version': 1,
        'modules': safe_modules,
        'goals': safe_goals,
        'prompts': safe_prompts,
    }
    validate_public(merge_public_data(base, payload))
    return payload, skipped


def sync_public_from_data(data: dict, public_path: Path = PUBLIC_PATH) -> tuple[dict, list[str]]:
    existing = json.loads(public_path.read_text(encoding='utf-8')) if public_path.is_file() else None
    combined = merge_public_data(initial(), existing)
    published = {p['id'] for p in combined['prompts']}
    data = copy.deepcopy(data)
    for p in data['prompts']:
        # Older clients did not persist --private. Never infer consent from absence.
        p.setdefault('private', p['id'] not in published)
    # Local edits to a known record supersede its exported copy, including privacy changes.
    local_ids = {p['id'] for p in data['prompts']}
    combined['prompts'] = [p for p in combined['prompts'] if p['id'] not in local_ids]
    combined = merge_public_data(combined, data)
    payload, skipped = sanitize_for_public(combined)
    from tempfile import NamedTemporaryFile
    with NamedTemporaryFile('w', dir=public_path.parent, encoding='utf-8', delete=False) as tmp:
        tmp.write(json.dumps(payload, ensure_ascii=False, indent=2) + '\n')
    Path(tmp.name).replace(public_path)
    return payload, skipped


def roadmap_view(snapshot):
    """Project a validated archive onto the read-only UI, without source or review data."""
    goals = [dict(id=g['id'], title=g['title'], feature=g.get('feature', ''), status=g['status'],
                  note=g['note'], deps=g['deps'], modules=g['modules'], evidence='') for g in snapshot['goals']]
    modules = [dict(id=m['id'], name=m['name'], files=[]) for m in snapshot['modules']]
    fields = ('id', 'goal', 'related', 'date', 'capturedAt', 'text', 'source', 'aiSummary')
    prompts = [dict({k: p[k] for k in fields if k in p}, changes={}, model='', note='')
               for p in snapshot['prompts']]
    return dict(version=1, goals=goals, prompts=prompts, modules=modules)


def export_static(
    out_dir: Path,
    *,
    repo_url: str = REPO_URL,
    max_commits: int = MAX_COMMITS,
    public_path: Path | None = PUBLIC_PATH,
) -> dict:
    data = roadmap_view(load_public_snapshot(public_path))
    layered = layered_graph(data['goals'])
    out = Path(out_dir)
    out.mkdir(parents=True, exist_ok=True)
    for name, source in STATIC_ASSETS.items():
        shutil.copy2(source, out / name)

    html = (HERE / 'index.html').read_text(encoding='utf-8')
    meta = '  <meta name="roadmap-static" content="./static-state.json">\n'
    if 'roadmap-static' not in html:
        html = html.replace('</head>', meta + '</head>', 1)
    (out / 'index.html').write_text(html, encoding='utf-8')

    branch = git('branch', '--show-current').strip() or 'main'
    payload = {
        'readonly': True,
        'repoUrl': repo_url,
        'rev': 0,
        'branch': branch,
        'statuses': STATUSES,
        'pending': 0,
        'data': data,
        'commits': [],
        'architecture': {'layerGraph': layered},
    }
    (out / 'static-state.json').write_text(
        json.dumps(payload, ensure_ascii=False, separators=(',', ':')),
        encoding='utf-8',
    )
    return {
        'out_dir': str(out),
        'goals': len(data['goals']),
        'prompts': len(data['prompts']),
        'layers': len(layered['layers']),
        'nodes': len(layered['nodes']),
        'edges': len(layered['edges']),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--out', type=Path, help='Target output directory for static GitHub Pages bundle')
    parser.add_argument('--sync-public', action='store_true',
                        help='Sync sanitized non-sensitive records from local SQLite archive into tools/roadmap/public.json')
    parser.add_argument('--check-public', action='store_true',
                        help='Verify tools/roadmap/public.json schema and secret/PII safety')
    parser.add_argument('--repo-url', default=REPO_URL)
    parser.add_argument('--max-commits', type=int, default=MAX_COMMITS)
    args = parser.parse_args()
    if args.sync_public:
        _, local_data = Archive(archive_path()).read()
        payload, skipped = sync_public_from_data(local_data)
        print(json.dumps({
            'public_path': str(PUBLIC_PATH),
            'goals': len(payload['goals']),
            'prompts': len(payload['prompts']),
            'skipped': skipped,
        }, ensure_ascii=False))
        return
    if args.check_public:
        merged = load_public_snapshot(PUBLIC_PATH)
        print(json.dumps({
            'status': 'ok',
            'goals': len(merged['goals']),
            'prompts': len(merged['prompts']),
        }, ensure_ascii=False))
        return
    if not args.out:
        parser.error('Specify --out <dir>, --sync-public, or --check-public')
    summary = export_static(args.out, repo_url=args.repo_url, max_commits=args.max_commits)
    print(json.dumps(summary, ensure_ascii=False))


if __name__ == '__main__':
    main()
