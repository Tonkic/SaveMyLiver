import test from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { transform } from '../adapters/pi-visual-memory/extension.mjs';
import { ageRequest } from '../adapters/pi-visual-memory/request.mjs';

const root = fileURLToPath(new URL('../', import.meta.url));
const python = resolve(root, process.platform === 'win32' ? '.venv/Scripts/python.exe' : '.venv/bin/python');
const py = (src, input) => execFileSync(python, ['-I', '-c', src], {input, encoding:'utf8', maxBuffer:8*1024**2}).trim();
const raw = py(`from PIL import Image
import base64,io,random
im=Image.frombytes('RGB',(1024,576),random.Random(19).randbytes(1024*576*3))
b=io.BytesIO();im.save(b,format='PNG');print(base64.b64encode(b.getvalue()).decode())`);
const img = {type:'input_image', image_url:'data:image/png;base64,'+raw,detail:'auto'};
const shot = (id, name='mcp_savemyliver_templates_observe_region') => [{type:'function_call',name,call_id:id,arguments:'{}'},{type:'function_call_output',call_id:id,output:[{type:'input_text',text:'已到达菜单'},img]}];
const next = {role:'user',content:'下一步'};
const costs = v => Buffer.byteLength(JSON.stringify(v));

test('age 0, 1, 4, 11: real codec, source fidelity, fresh resizing', async () => {
  let previous = Infinity;
  for (const [age,width] of [[0,1024],[1,768],[4,480],[11,192]]) {
    const payload = {input:[...shot('a'),...Array(age).fill(next)]};
    const result = await transform(payload,root);
    const url = result.input[1].output[1].image_url;
    const size = Number(py('from PIL import Image; import base64,io,sys; print(Image.open(io.BytesIO(base64.b64decode(sys.stdin.buffer.read()))).width)',url.split(',')[1]));
    assert.equal(size,width); assert.ok(url.length<previous); previous=url.length;
    assert.ok(payload.input[1].output[1].image_url===img.image_url);
    if (!age) assert.equal(result,payload);
    console.log(`age=${age} width=${size} encodedUrlBytes=${url.length}`);
  }
});
test('duplicate history never replaces a current screenshot or unrelated attachment',async()=>{
  const payload={input:[...shot('a'),...shot('b','other'),{role:'user',content:[img]},...shot('c')]};
  const result=await ageRequest(payload,()=>assert.fail('identical copy should not be encoded'));
  assert.equal(result.input[1].output[1].type,'input_text');
  for(const i of [3,4,6]) assert.equal(result.input[i],payload.input[i]);
  assert.deepEqual(result.input[1].output[0],payload.input[1].output[0]);
});
test('UTF-8 budget steps down before omitting; source outside budget stays untouched',async()=>{
  const p={input:[...shot('a'),next],tools:[{description:'测试字节预算'}]};
  const base=await ageRequest(p,()=>null);
  const limit=costs(base)+500;
  const tiers=[];
  const out=await ageRequest(p,(_,tier)=>{tiers.push(tier);return 'data:image/jpeg;base64,'+'A'.repeat([2000,1000,180][tier]);},{maxBytes:limit});
  assert.deepEqual(tiers,[0,1,2]); assert.ok(costs(out)<=limit); assert.equal(out.input[1].output[1].type,'input_image');
  assert.deepEqual(await ageRequest(p,()=>assert.fail(),{maxBytes:1}),base);
  assert.equal(await transform(p,resolve(root,'another-project')),p);
});
