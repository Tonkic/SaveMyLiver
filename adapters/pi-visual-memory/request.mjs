import { createHash } from 'node:crypto';

const screenshot = /^(?:(?:mcp_)?savemyliver_(?:templates_)?(?:observe_region|game_observe|game_act|event_run)|observe_region|game_observe|game_act|event_run|(?:mcp_)?yomori_(?:yomori_)?(?:observe|screenshot)|yomori_screenshot)$/;
const bytes = value => Buffer.byteLength(JSON.stringify(value), 'utf8');
const mark = reason => ({ type: 'input_text', text: `[Historical screenshot: ${reason}; see the original tool result.]` });

// Input is one assembled Responses request. Never mutate the payload or its messages.
export async function ageRequest(payload, encode, { maxBytes = 48 * 1024 ** 2 } = {}) {
  if (!Array.isArray(payload?.input)) return payload;
  const calls = new Map(), frames = [];
  let step = 0, batch = false;
  for (const [index, item] of payload.input.entries()) {
    if (!item) continue;
    if (item.type === 'function_call' || item.type === 'custom_tool_call') {
      if (!batch) step++;
      batch = true;
      calls.set(item.call_id, { step, name: item.name });
    } else if (item.type === 'function_call_output' || item.type === 'custom_tool_call_output') {
      batch = false;
      const call = calls.get(item.call_id);
      if (!call || !screenshot.test(call.name) || !Array.isArray(item.output)) continue;
      for (const [slot, part] of item.output.entries()) {
        if (part?.type === 'input_image' && typeof part.image_url === 'string' &&
            /^data:image\/(?:png|jpeg|webp);base64,/i.test(part.image_url)) {
          frames.push({ index, slot, part, step: call.step });
        }
      }
    } else if (item.role === 'user') {
      batch = false; step++;
    } else if (item.role === 'assistant') batch = false;
  }
  if (!frames.some(f => f.step < step)) return payload;
  const result = { ...payload, input: payload.input.slice() };
  const set = (f, part) => {
    if (result.input[f.index] === payload.input[f.index]) {
      const item = payload.input[f.index];
      result.input[f.index] = { ...item, output: item.output.slice() };
    }
    result.input[f.index].output[f.slot] = part;
  };
  const seen = new Set(), old = [];
  // Put all historical images aside first. Reserve the real size of everything else,
  // including user images, current images, tool definitions, Unicode and omission notes.
  for (const f of [...frames].reverse()) {
    const key = createHash('sha256').update(f.part.image_url).digest('hex');
    const dup = seen.has(key); seen.add(key);
    if (f.step === step) continue;
    const placeholder = mark(dup ? 'identical newer frame retained in history' : 'preview omitted');
    set(f, placeholder);
    if (!dup) old.push({ ...f, placeholder });
  }
  let remaining = maxBytes - bytes(result);
  for (const f of old) {
    if (remaining <= 0) break;
    const age = step - f.step;
    const url = f.part.image_url;
    if (url.length > 16 * 1024 ** 2 + 32) continue;
    for (let tier = age <= 3 ? 0 : age <= 10 ? 1 : 2; tier <= 2; tier++) {
      const preview = await encode(url.slice(url.indexOf(',') + 1), tier);
      if (!preview) break;
      // Some tiny palette PNGs are already smaller than an equivalent JPEG.
      const part = { ...f.part, image_url: preview.length < url.length ? preview : url };
      const delta = bytes(part) - bytes(f.placeholder);
      if (delta > remaining) continue;
      set(f, part); remaining -= delta; break;
    }
  }
  return result;
}
