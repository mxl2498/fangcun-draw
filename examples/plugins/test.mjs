// Exercise the real JS object model with an in-memory replacement for native calls.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
import vm from 'node:vm';
const read = path => readFileSync(new URL(path, import.meta.url), 'utf8');
const rust = read('../../apps/tracedraw/src/scripting.rs');
const runtime = ['COMMON','PRELUDE'].map(key => {
  const prefix = 'const ' + key + ': &str = r#"';
  assert.ok(rust.includes(prefix));
  return rust.split(prefix)[1].split('"#;')[0];
}).join('\n');

function run(name, answers, ids = [1], failAt = '') {
  const {digest, ...manifest} = JSON.parse(read(name + '/manifest.json'));
  assert.equal(manifest.name, name);
  assert.equal(manifest.entry, 'main.js');
  assert.equal(digest, 'sha256:' + createHash('sha256').update(JSON.stringify(manifest)).digest('hex'));
  const permissions = {'grid-layout':['local_edit','local_read'], 'qr-place':['local_edit'],
    'batch-export':['local_read','write_disk']};
  assert.deepEqual(manifest.permissions, permissions[name]);
  const calls = [];
  const context = vm.createContext({__td(method, payload) {
    const args = JSON.parse(payload);
    calls.push({method, ...args});
    if (method === 'export' && args.path === failAt) throw Error('simulated disk failure');
    return JSON.stringify({id:calls.length + 1, page:1, ids});
  }});
  vm.runInContext(runtime, context);
  context.prompt = () => answers.shift();
  const plugin = vm.runInContext(read(name + '/main.js') + '\nTraceDrawPlugin', context);
  assert.equal(plugin.name, name);
  assert.equal(plugin.version, manifest.version);
  assert.deepEqual(calls, []);
  plugin.run();
  return method => calls.filter(c => c.method === method);
}
const grid = run('grid-layout',['3,2,12,15'],[1,2]);
assert.equal(grid('duplicate').length,10);
assert.deepEqual(grid('duplicate').at(-1),{method:'duplicate',id:2,dx:24,dy:15});
for (const answer of [null,'3,2,0,4','100,100,1,1','1.1,2,3,4'])
  assert.equal(run('grid-layout',[answer])('duplicate').length,0);
assert.equal(run('grid-layout',['2,2,3,4'],[])('duplicate').length,0);
for (const answer of [null,'中文','123456789012345678'])
  assert.equal(run('qr-place',[answer])('create_rect').length,0);
const qr = run('qr-place',['Fangcun-2026']);
const boxes = qr('create_rect');
assert.equal(boxes[0].w,29);
assert.equal(qr('group')[0].ids.length,boxes.length);
assert.equal(qr('select').length,1);
const rows = Array.from({length:21},()=>Array(21).fill('0'));
for (const b of boxes.slice(1)) rows[34-b.y].fill('1',b.x-14,b.x-14+b.w);
const fingerprint = createHash('sha256').update(rows.flat().join('')).digest('hex');
assert.equal(fingerprint,'4a6b6d02f885496f4c7e26271b626bf66fbc35750a5cbf07499f7e5a5b48ad10');
for (const base of [null,'//server/a','../a','/test/../a','https://example.org/x'])
  assert.equal(run('batch-export',[base,'EXPORT'])('export').length,0);
assert.equal(run('batch-export',['/tmp/a',null])('export').length,0);
assert.deepEqual(run('batch-export',['/tmp/a','EXPORT'])('export').map(c=>c.path),
  ['/tmp/a.svg','/tmp/a.pdf']);
const failed = run('batch-export',['/tmp/a','EXPORT'],[1],'/tmp/a.svg');
assert.equal(failed('export').length,1);
assert.match(failed('log')[0].text,/Stopped/);
console.log('OK: three manifests, grid, QR, export, cancellation and simulated write failure');
