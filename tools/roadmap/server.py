"""Local-only SML development roadmap. No write operations on Git or the repository."""
import argparse
import hashlib
import json
import os
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from contextlib import closing
from pathlib import Path
import re
import sqlite3
import time
import subprocess
from datetime import datetime
from urllib.parse import parse_qs, urlsplit
import webbrowser

from seed import initial, migrate_features
from architecture import describe

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
MAX_SIZE = 4 * 1024 * 1024
TTL = 7 * 86400
STATUSES = ['计划中', '开发中', '已实现', '已验收', '阻塞', '已废弃']
ASSETS = {'/': ('index.html', 'text/html'), '/app.js': ('app.js', 'text/javascript'),
          '/style.css': ('style.css', 'text/css'), '/map.css': ('map.css', 'text/css'),
          '/architecture.js': ('architecture.js', 'text/javascript'),
          '/architecture.css': ('architecture.css', 'text/css'),
          '/dag.js': (ROOT / 'docs/developer/dag.js', 'text/javascript'),
          '/dag.css': (ROOT / 'docs/developer/dag.css', 'text/css'),
          '/engineering.js': (ROOT / 'docs/developer/engineering.js', 'text/javascript'),
          '/engineering.css': (ROOT / 'docs/developer/engineering.css', 'text/css'),
          '/map.js': ('map.js', 'text/javascript')}


def archive_path():
    base = Path(os.getenv('LOCALAPPDATA') or Path.home() / '.local' / 'share')
    project = hashlib.sha256(str(ROOT).encode()).hexdigest()[:16]
    path = base / 'SaveMyLiver' / 'roadmap' / (project + '.sqlite3')
    if path.resolve().is_relative_to(ROOT):
        raise ValueError('Private data must be outside the repository.')
    return path


def git(*args):
    return subprocess.check_output(['git', '--no-pager', '--literal-pathspecs', *args],
                                   cwd=ROOT, timeout=30, stderr=subprocess.PIPE).decode('utf-8', 'replace')


def architecture(goals=()):
    return describe(ROOT, git('ls-files', '-z', '--', 'src').split('\0'), goals)


def history():
    raw = git('log', '--no-ext-diff', '--no-textconv', '--format=%x1e%H%x00%cs%x00%s',
              '--no-renames', '--numstat', '-z', 'HEAD')
    commits = []
    for entry in raw.split('\x1e')[1:]:
        sha, date, title, stats = entry.split('\0', 3)
        files = {}
        for row in stats.lstrip('\n').split('\0'):
            if row:
                add, remove, path = row.split('\t', 2)
                files[path] = [add, remove]
        commits.append(dict(sha=sha, date=date, title=title, files=files))
    return commits


def check(ok, message='记录格式不正确'):
    if not ok:
        raise ValueError(message)


def validate(data):
    check(isinstance(data, dict) and data.get('version') == 1)
    groups = {}
    for kind in ('modules', 'goals', 'prompts'):
        items = data.get(kind)
        check(isinstance(items, list))
        index = groups[kind] = {}
        for item in items:
            check(isinstance(item, dict))
            key = item.get('id')
            check(isinstance(key, str) and re.fullmatch('[a-zA-Z0-9_-]{1,64}', key) and key not in index)
            index[key] = item

    def fields(obj, keys, required=()):
        for key in keys.split():
            check(isinstance(obj.get(key), str) and (key not in required or obj[key].strip()))

    def refs(obj, key, choices=None):
        values = obj.get(key)
        check(isinstance(values, list) and all(isinstance(x, str) and x.strip() for x in values))
        check(len(set(values)) == len(values))
        if choices is not None:
            check(all(x in choices for x in values), '关联的目标或模块不存在')
        return values

    for m in groups['modules'].values():
        fields(m, 'name', ['name'])
        for path in refs(m, 'files'):
            check(not path.startswith('/') and not any(x in path for x in ('\\', ':', '\0', '\n'))
                  and '..' not in path.split('/'), '请使用仓库相对路径')
    remaining = {}
    for key, g in groups['goals'].items():
        fields(g, 'title note evidence', ['title'])
        check(g.get('status') in STATUSES)
        check(g['status'] != '已验收' or g['evidence'].strip(), '请先填写验收证据')
        refs(g, 'modules', groups['modules'])
        check(isinstance(g.get('feature', ''), str))
        check(isinstance(g.get('reviews', []), list))
        for review in g.get('reviews', []):
            check(isinstance(review, dict))
            fields(review, 'title note evidence', ['title'])
            check(review.get('status') in ('待复核', '已复核', '未通过'))
            check(review['status'] == '待复核' or review['evidence'].strip(), '请填写复核依据和结果')
        remaining[key] = set(refs(g, 'deps', groups['goals']))
    while remaining:
        ready = {k for k, deps in remaining.items() if not deps}
        check(ready, '目标依赖形成了循环，请重新选择前置目标')
        remaining = {k: deps - ready for k, deps in remaining.items() if deps}
    for p in groups['prompts'].values():
        fields(p, 'goal text model date note', ['text', 'date'])
        check(p['goal'] in groups['goals'] and p.get('source') in ['原文', '摘要'])
        check(isinstance(p.get('agent', ''), str))
        check(isinstance(p.get('private', False), bool))
        check(isinstance(p.get('aiSummary', False), bool) and (not p.get('aiSummary') or p['source'] == '摘要'))
        if p.get('aiSummary'):
            check(len(p['text']) <= 300, 'AI 整理摘要不能超过 300 字')
        if 'related' in p:
            check(p['goal'] not in refs(p, 'related', groups['goals']), '无需关联主目标自身')
        check(isinstance(p.get('changes'), dict))
        if 'codeFiles' in p:
            refs(p, 'codeFiles')
        for sha in p['changes']:
            check(re.fullmatch('[a-f0-9]{40}', sha) and refs(p['changes'], sha))


class Archive:
    def __init__(self, path):
        self.path = path
        path.parent.mkdir(parents=True, exist_ok=True)
        with closing(sqlite3.connect(path)) as db, db:
            db.execute('CREATE TABLE IF NOT EXISTS state (id INTEGER PRIMARY KEY, rev INTEGER, body TEXT)')
            db.execute('INSERT OR IGNORE INTO state VALUES (1,0,?)', (json.dumps(initial()),))
            db.execute('CREATE TABLE IF NOT EXISTS baselines (id TEXT PRIMARY KEY, started INTEGER, files TEXT)')
            db.execute('CREATE TABLE IF NOT EXISTS plans (id TEXT PRIMARY KEY, body TEXT NOT NULL)')
            db.execute('''CREATE TRIGGER IF NOT EXISTS drop_plan AFTER DELETE ON baselines
                          BEGIN DELETE FROM plans WHERE id=OLD.id; END''')
            # Keep pending records from the retired desktop adapter, without opening chat data.
            db.execute('''CREATE TABLE IF NOT EXISTS inbox (
                id TEXT PRIMARY KEY, created INTEGER, model TEXT, body TEXT, files TEXT DEFAULT '[]')''')
            if 'files' not in [row[1] for row in db.execute('PRAGMA table_info(inbox)')]:
                db.execute("ALTER TABLE inbox ADD COLUMN files TEXT NOT NULL DEFAULT '[]'")
            data = json.loads(db.execute('SELECT body FROM state WHERE id=1').fetchone()[0])
            if migrate_features(data):
                validate(data)
                db.execute('UPDATE state SET rev=rev+1,body=? WHERE id=1',
                           (json.dumps(data, ensure_ascii=False),))

    def read(self):
        with closing(sqlite3.connect(self.path)) as db:
            rev, body = db.execute('SELECT rev,body FROM state WHERE id=1').fetchone()
        return rev, json.loads(body)

    def plans(self):
        with closing(sqlite3.connect(self.path)) as db:
            rows = db.execute('''SELECT body FROM plans JOIN baselines USING(id)
                                 WHERE started>=? ORDER BY started DESC,id''', (int(time.time()) - TTL,))
            return [json.loads(body) for body, in rows]

    def inbox(self):
        with closing(sqlite3.connect(self.path)) as db:
            return [dict(id=key, date=datetime.fromtimestamp(stamp/1000).isoformat(timespec='seconds'),
                         model=model, text=body, codeFiles=json.loads(files))
                    for key, stamp, model, body, files in db.execute(
                        'SELECT id,created,model,body,files FROM inbox ORDER BY created DESC')]

    def discard(self, key):
        with closing(sqlite3.connect(self.path)) as db, db:
            db.execute('DELETE FROM inbox WHERE id=?', (key,))

    def revision(self):
        with closing(sqlite3.connect(self.path)) as db:
            return db.execute('SELECT rev FROM state WHERE id=1').fetchone()[0]

    def write(self, rev, data, index, inbox_id=None, *, baseline=None):
        validate(data)
        current, old = self.read()
        if current != rev:
            raise Conflict()
        previous = {p['id']: p['changes'] for p in old['prompts']}
        for p in data['prompts']:
            for sha, paths in p['changes'].items():
                allowed = index.get(sha, previous.get(p['id'], {}).get(sha, []))
                check(all(path in allowed for path in paths), '文件不属于该提交，请刷新历史')
        body = json.dumps(data, ensure_ascii=False, separators=(',', ':'))
        check(len(body.encode()) <= MAX_SIZE - 256, '档案接近 4 MiB 上限，请先整理记录')
        with closing(sqlite3.connect(self.path)) as db, db:
            changed = db.execute('UPDATE state SET rev=rev+1,body=? WHERE id=1 AND rev=?', (body, rev))
            if not changed.rowcount:
                raise Conflict()
            if baseline is not None and not db.execute('DELETE FROM baselines WHERE id=?', (baseline,)).rowcount:
                raise Conflict()
            if inbox_id is not None:
                check(isinstance(inbox_id, str) and any(p['id'] == inbox_id for p in data['prompts']),
                      '请先关联提示词')
                if not db.execute('DELETE FROM inbox WHERE id=?', (inbox_id,)).rowcount:
                    raise Conflict()
        return rev + 1


class Conflict(Exception):
    pass


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass  # No request paths or private data in logs.

    def reply(self, status, body, mime='application/json'):
        if not isinstance(body, bytes):
            body = json.dumps(body, ensure_ascii=False).encode()
        self.send_response(status)
        self.send_header('Content-Type', mime + '; charset=utf-8')
        self.send_header('Content-Length', str(len(body)))
        self.send_header('Cache-Control', 'no-store')
        self.send_header('X-Content-Type-Options', 'nosniff')
        self.send_header('Cross-Origin-Resource-Policy', 'same-origin')
        self.send_header('Content-Security-Policy', "default-src 'self'; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'")
        self.end_headers()
        self.wfile.write(body)

    def handle_api(self, post=False):
        host = f'127.0.0.1:{self.server.server_port}'
        if (self.headers.get('Host') != host or self.headers.get('Origin', 'http://' + host) != 'http://' + host
                or self.headers.get('Sec-Fetch-Site', 'none') not in ('none', 'same-origin')):
            return self.reply(403, '仅允许本机同源访问')
        url = urlsplit(self.path)
        if not post and url.path in ASSETS:
            name, mime = ASSETS[url.path]
            return self.reply(200, (HERE / name).read_bytes(), mime)
        if self.headers.get('X-Roadmap') != '1':
            return self.reply(403, '仅允许工作台访问')
        try:
            if not post and url.path == '/api/progress':
                return self.reply(200, dict(rev=self.server.archive.revision(), plans=self.server.archive.plans()))
            if not post and url.path == '/api/revision':
                return self.reply(200, self.server.archive.revision())
            if not post and url.path == '/api/inbox':
                return self.reply(200, self.server.archive.inbox())
            if post and url.path in ('/api/state', '/api/inbox'):
                size = int(self.headers.get('Content-Length', '0'))
                if not 0 < size <= MAX_SIZE:
                    return self.reply(413, '记录总大小上限为 4 MiB')
                req = json.loads(self.rfile.read(size))
                check(isinstance(req, dict))
                if url.path == '/api/inbox':
                    check(isinstance(req.get('discard'), str))
                    self.server.archive.discard(req['discard'])
                    return self.reply(200, self.server.archive.inbox())
                check(isinstance(req.get('rev'), int))
                rev = self.server.archive.write(req['rev'], req.get('data'), self.server.index, req.get('inboxId'))
                return self.reply(200, {'rev': rev})
            if not post and url.path == '/api/state':
                rev, data = self.server.archive.read()
                head = git('rev-parse', 'HEAD').strip()
                branch = git('branch', '--show-current').strip() or 'HEAD'
                cache = getattr(self.server, 'history_cache', None)
                if cache and cache[0] == head:
                    commits = cache[1]
                else:
                    commits = history()
                    self.server.history_cache = (head, commits)
                    self.server.index = {c['sha']: c['files'] for c in commits}
                return self.reply(200, dict(rev=rev, data=data, commits=commits, branch=branch,
                                            statuses=STATUSES, pending=len(self.server.archive.inbox()),
                                            architecture=architecture(data['goals']),
                                            plans=self.server.archive.plans()))
            if not post and url.path == '/api/diff':
                args = parse_qs(url.query)
                sha, path = args['sha'][0], args['path'][0]
                check(path in self.server.index.get(sha, {}), '没有对应的提交文件')
                patch = git('show', '--format=', '--no-ext-diff', '--no-textconv', '--no-renames',
                            '--no-color', sha, '--', path)
                return self.reply(200, dict(patch=patch[:250000], clipped=len(patch) > 250000))
            self.reply(404, '没有该资源')
        except Conflict:
            self.reply(409, '本机档案已更新。请复制未保存内容，关闭编辑框后重试。')
        except (KeyError, TypeError, UnicodeError, json.JSONDecodeError, RecursionError):
            self.reply(400, '记录格式不正确')
        except ValueError as exc:
            self.reply(400, str(exc))
        except (OSError, sqlite3.Error, subprocess.SubprocessError):
            self.reply(500, '无法访问本地存档或 Git 历史，请检查仓库与文件权限。')

    def do_GET(self):
        self.handle_api()

    def do_POST(self):
        self.handle_api(True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--port', type=int, default=8765)
    parser.add_argument('--no-open', action='store_true')
    args = parser.parse_args()
    path = archive_path()
    with ThreadingHTTPServer(('127.0.0.1', args.port), Handler) as server:
        server.archive = Archive(path)
        server.index = {}
        url = f'http://127.0.0.1:{server.server_port}/'
        print(f'Roadmap: {url}\nLocal archive: {path}\nCtrl+C to stop', flush=True)
        if not args.no_open:
            webbrowser.open(url)
        try:
            server.serve_forever()
        except KeyboardInterrupt:
            pass


if __name__ == '__main__':
    main()
