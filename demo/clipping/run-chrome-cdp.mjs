// BEG-034: ejecuta la demo en Chrome real (Flatpak) sondeando por
// CDP en tiempo real hasta que la pagina fija
// document.body.dataset.verdict, y vuelca #result. Necesario porque
// --virtual-time-budget + --dump-dom (BEG-032) vuelca antes de que
// la compilacion WASM del Worker termine (intermitente, sondeado);
// ver README.md. Uso:
//   node run-chrome-cdp.mjs file:///…/demo/clipping/index.html [puerto] [host]
const url = process.argv[2];
const port = process.argv[3] || '9333';
const host = process.argv[4] || '127.0.0.1';

let version = null;
for (let i = 0; i < 100 && !version; i++) {
  try {
    const r = await fetch(`http://${host}:${port}/json/version`);
    if (r.ok) version = await r.json();
  } catch {}
  if (!version) await new Promise((s) => setTimeout(s, 300));
}
if (!version) { console.log('CDP no disponible'); process.exit(2); }

const ws = new WebSocket(version.webSocketDebuggerUrl);
await new Promise((res, rej) => { ws.onopen = res; ws.onerror = rej; });
let seq = 0;
const pending = new Map();
ws.onmessage = (m) => {
  const msg = JSON.parse(m.data);
  if (msg.id && pending.has(msg.id)) { pending.get(msg.id)(msg); pending.delete(msg.id); }
};
function send(method, params = {}, sessionId) {
  const id = ++seq;
  return new Promise((res) => {
    pending.set(id, res);
    ws.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
  });
}
const { result: { targetId } } = await send('Target.createTarget', { url: 'about:blank' });
const { result: { sessionId } } = await send('Target.attachToTarget', { targetId, flatten: true });
await send('Page.enable', {}, sessionId);
await send('Runtime.enable', {}, sessionId);
await send('Page.navigate', { url }, sessionId);

let verdict = null, text = '';
const deadline = Date.now() + 90_000;
while (Date.now() < deadline && verdict !== 'PASS' && verdict !== 'FAIL') {
  await new Promise((s) => setTimeout(s, 300));
  const r = await send('Runtime.evaluate', { expression: 'document.body ? document.body.dataset.verdict : null', returnByValue: true }, sessionId);
  verdict = r.result?.result?.value ?? null;
}
const t = await send('Runtime.evaluate', { expression: "document.getElementById('result')?.textContent ?? '(sin #result)'", returnByValue: true }, sessionId);
text = t.result?.result?.value ?? '';
console.log(`cdp_verdict=${verdict}`);
console.log(text);
ws.close();
process.exit(verdict === 'PASS' ? 0 : 1);
