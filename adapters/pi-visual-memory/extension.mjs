import { spawn } from 'node:child_process';
import { createInterface } from 'node:readline';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { ageRequest } from './request.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(process.env.SAVEMYLIVER_VISUAL_MEMORY_ROOT || join(here, '..', '..'));
const normalize = p => process.platform === 'win32' ? resolve(p).toLowerCase() : resolve(p);

// One lazy worker per request, one image in flight, no pixel or transcript logging.
export async function transform(payload, cwd, options = {}) {
  if (!cwd || normalize(cwd) !== normalize(root)) return payload;
  const python = join(root, '.venv', ...(process.platform === 'win32' ? ['Scripts', 'python.exe'] : ['bin', 'python']));
  let child, lines, failed = false, timer;
  async function encode(raw, tier) {
    if (failed) return null;
    if (!child) {
      child = spawn(python, ['-I', '-B', join(here, 'preview.py')], {
        cwd: here, windowsHide: true, stdio: ['pipe', 'pipe', 'ignore'],
      });
      child.on('error', () => { failed = true; });
      child.stdin.on('error', () => { failed = true; });
      lines = createInterface({ input: child.stdout, crlfDelay: Infinity })[Symbol.asyncIterator]();
      timer = setTimeout(() => { failed = true; child.kill(); }, 8000);
      timer.unref();
    }
    try {
      child.stdin.write(JSON.stringify([raw, tier]) + '\n');
      const line = await lines.next();
      if (line.done) { failed = true; return null; }
      return JSON.parse(line.value);
    } catch { failed = true; return null; }
  }
  try { return await ageRequest(payload, encode, options); }
  finally { clearTimeout(timer); child?.stdin.destroy(); child?.kill(); }
}

export default function register(pi) {
  pi.on('before_provider_request', async ({ payload }, ctx) => {
    const result = await transform(payload, ctx.cwd);
    return result === payload ? undefined : result;
  });
}
