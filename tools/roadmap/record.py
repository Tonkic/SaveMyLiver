"""Record one completed development request without reading client conversations."""
import argparse
from contextlib import closing
from datetime import datetime
import hashlib
import json
from pathlib import Path
import re
import sqlite3
import subprocess
import sys
import time
import uuid

from server import Archive, Conflict, ROOT, archive_path, check, git

SENSITIVE = re.compile(
    r'-----BEGIN .*PRIVATE KEY|(?:sk-|ghp_|github_pat_|AKIA)[A-Za-z0-9_-]{12,}'
    r'|\bbearer\s+\S+|(?:password|passwd|token|api[_ -]?key|secret|密码|密钥)[\s"\']*[:=：]'
    r'|<system[-_ ]|<environment_context>|<turn_aborted>|data:[^;]+;base64,', re.I)
CODE = set('.rs .py .js .ts .jsx .tsx .mjs .html .css .ps1 .psm1 .sh .cmd .bat .iss'.split())
TTL = 7 * 86400


def development_file(name):
    path = Path(name)
    return (name in ('Cargo.toml', 'Cargo.lock', 'build.rs')
            or (path.parts[0] in {'src', 'tests', 'tools', 'ideas', 'examples'} and path.suffix.lower() in CODE)
            or (path.parent.as_posix() == '.github/workflows' and path.suffix in {'.yml', '.yaml'})
            or (len(path.parts) == 3 and path.parts[0] == 'event_packs' and path.name == 'graph.json'))


def snapshot():
    # Working tree bytes, not HEAD: already-dirty files and untracked additions matter.
    root = ROOT.resolve()
    result = {}
    for name in git('ls-files', '-z', '--cached', '--others', '--exclude-standard').split('\0'):
        if not name or not development_file(name):
            continue
        path = root / name
        if path.is_symlink() or not path.is_file() or not path.resolve().is_relative_to(root):
            continue
        result[name] = hashlib.sha256(path.read_bytes()).hexdigest()
    return result


def begin(store, files):
    key = uuid.uuid4().hex
    now = int(time.time())
    with closing(sqlite3.connect(store.path)) as db, db:
        db.execute('DELETE FROM baselines WHERE started<?', (now - TTL,))
        db.execute('INSERT INTO baselines VALUES(?,?,?)', (key, now, json.dumps(files)))
    return key


def cancel(store, key):
    with closing(sqlite3.connect(store.path)) as db, db:
        db.execute('DELETE FROM baselines WHERE id=?', (key,))


def target(data, goal, feature, title):
    if goal:
        check(any(g['id'] == goal for g in data['goals']), '开发项不存在，请执行 goals 核对 ID')
        return goal
    check(feature and title and len(feature) <= 60 and len(title) <= 90, '请提供功能名和开发项名称')
    matches = [g['id'] for g in data['goals'] if g.get('feature') == feature and g['title'] == title]
    check(len(matches) <= 1, '同名开发项不唯一，请改用 --goal')
    if matches:
        return matches[0]
    key = uuid.uuid4().hex
    data['goals'].append(dict(id=key, title=title, feature=feature, status='开发中', modules=[],
                              deps=[], reviews=[], evidence='', note=''))
    return key


def finish(store, key, paths, agent, text, *, goal=None, feature='', title='', summary=False):
    with closing(sqlite3.connect(store.path)) as db:
        row = db.execute('SELECT files FROM baselines WHERE id=? AND started>=?',
                         (key, int(time.time()) - TTL)).fetchone()
    if not row:
        if any(p['id'] == key for p in store.read()[1]['prompts']):
            return 'Already recorded.'
        raise ValueError('基线不存在或已过期，不能追补为本轮自动记录')
    before, after = json.loads(row[0]), snapshot()
    chosen = {p.replace('\\', '/').removeprefix('./') for p in paths}
    check(chosen and all(p in before or p in after for p in chosen), '请只指定可记录的仓库相对开发文件')
    changed = sorted(p for p in chosen if before.get(p) != after.get(p))
    if not changed:
        cancel(store, key)
        return 'Skipped: no net changes.'
    check(text.strip() and len(text) <= 16000 and agent.strip() and len(agent) <= 100
          and not any(SENSITIVE.search(s) for s in (text, agent, feature, title)),
          '输入为空、超长或疑似含敏感信息，未记录')
    now = datetime.now().astimezone().isoformat(timespec='seconds')
    for _ in range(3):
        rev, data = store.read()
        if any(p['id'] == key for p in data['prompts']):
            return 'Already recorded.'
        dest = target(data, goal, feature.strip(), title.strip())
        data['prompts'].insert(0, dict(id=key, goal=dest, text=text, agent=agent, model='',
                                      source='摘要' if summary else '原文', date=now[:10], capturedAt=now,
                                      codeFiles=changed, changes={}, note=''))
        try:
            store.write(rev, data, {}, baseline=key)
            return f'Recorded: {dest} ({len(changed)} files).'
        except Conflict:
            continue
    raise ValueError('档案已更新，请使用同一基线重试')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest='action', required=True)
    commands.add_parser('goals', help='List development item IDs and titles')
    commands.add_parser('begin', help='Save file fingerprints and print a request ID')
    commands.add_parser('cancel').add_argument('id')
    sys.stdout.reconfigure(encoding='utf-8')
    sys.stderr.reconfigure(encoding='utf-8')
    end = commands.add_parser('finish', help='Read one UTF-8 user prompt from stdin')
    end.add_argument('id')
    end.add_argument('--agent', required=True)
    dest = end.add_mutually_exclusive_group(required=True)
    dest.add_argument('--goal')
    dest.add_argument('--feature')
    end.add_argument('--title', default='')
    end.add_argument('--summary', action='store_true')
    end.add_argument('--files', nargs='+', required=True)
    args = parser.parse_args()
    store = Archive(archive_path())
    if args.action == 'begin':
        print(begin(store, snapshot()))
    elif args.action == 'goals':
        for g in store.read()[1]['goals']:
            print(g['id'], g.get('feature', ''), g['title'], sep='\t')
    elif args.action == 'cancel':
        cancel(store, args.id)
    else:
        check(bool(args.feature) == bool(args.title), '--feature 和 --title 必须配合使用')
        text = sys.stdin.buffer.read(65537).decode('utf-8-sig').removesuffix('\n').removesuffix('\r')
        print(finish(store, args.id, args.files, args.agent, text, goal=args.goal,
                     feature=args.feature or '', title=args.title, summary=args.summary))


if __name__ == '__main__':
    try:
        main()
    except (OSError, UnicodeError, sqlite3.Error, subprocess.SubprocessError):
        sys.exit('Cannot read UTF-8 input, project files or local archive.')
    except ValueError as exc:
        sys.exit(str(exc))
