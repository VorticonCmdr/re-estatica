// usage: node cdp.mjs <route> <out.png> [waitMs] [jsToEval] [width] [height]
import { spawn } from 'node:child_process';
import { writeFileSync } from 'node:fs';
const [route, out, waitMs = '2500', js = '', W = '1600', H = '950'] = process.argv.slice(2);
const S = process.env.SHOT_DIR ? process.env.SHOT_DIR.replace(/\/?$/, "/") : new URL(".", import.meta.url).pathname;
const port = 9300 + Math.floor(Math.random() * 500);
const chrome = spawn('/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', ['--headless=new', `--remote-debugging-port=${port}`, '--enable-unsafe-swiftshader', '--use-angle=swiftshader', '--hide-scrollbars',
  `--user-data-dir=${S}chrome-profile2`, `--window-size=${W},${H}`, '--autoplay-policy=no-user-gesture-required', 'about:blank'], { stdio: 'ignore' });
const sleep = ms => new Promise(r => setTimeout(r, ms));
let target;
for (let i = 0; i < 50 && !target; i++) { await sleep(200); try { target = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find(t => t.type === 'page'); } catch {} }
const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise(r => ws.onopen = r);
let id = 0; const pending = new Map();
ws.onmessage = m => { const d = JSON.parse(m.data);
  if (d.id && pending.has(d.id)) { pending.get(d.id)(d.result ?? d.error); pending.delete(d.id); }
  if (d.method === 'Runtime.consoleAPICalled' && ['error', 'warning'].includes(d.params.type)) console.log('[console.' + d.params.type + ']', d.params.args.map(a => a.value ?? a.description).join(' ').slice(0, 600));
  if (d.method === 'Runtime.exceptionThrown') console.log('[exception]', (d.params.exceptionDetails.exception?.description ?? d.params.exceptionDetails.text).slice(0, 900));
};
const send = (method, params = {}) => new Promise(r => { pending.set(++id, r); ws.send(JSON.stringify({ id, method, params })); });
await send('Runtime.enable'); await send('Page.enable');
await send('Emulation.setDeviceMetricsOverride', { width: +W, height: +H, deviceScaleFactor: 1, mobile: false });
await send('Page.navigate', { url: (process.env.BASE_URL || 'http://localhost:5173/viewer.html') + route });
for (let i = 0; i < 100; i++) { await sleep(200); const r = await send('Runtime.evaluate', { expression: process.env.READY_JS || '!!document.querySelector(".app")' }); if (r.result?.value) break; }
await sleep(+waitMs);
if (js) { const r = await send('Runtime.evaluate', { expression: js, awaitPromise: true, returnByValue: true }); console.log('[eval]', JSON.stringify(r.result?.value ?? r.exceptionDetails?.exception?.description ?? r).slice(0, 3000)); await sleep(700); }
const shot = await send('Page.captureScreenshot', { format: 'png' });
writeFileSync(S + out, Buffer.from(shot.data, 'base64'));
ws.close(); chrome.kill();
process.exit(0);
