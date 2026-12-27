// Runs `pinchwheel --demo` over a real Chrome page and measures the zoom.
// Usage (Windows): node tests/browser.mjs <pinchwheel.exe> [extra options]
import { spawn, execFileSync } from 'node:child_process';
import { existsSync, mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const [exe, ...options] = process.argv.slice(2);
const chrome = [
  'C:/Program Files/Google/Chrome/Application/chrome.exe',
  'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe',
].find(existsSync);
const PORT = 9333;
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

const html = '<body style="margin:0;height:3000px;background:repeating-linear-gradient(45deg,#eee 0 40px,#9cf 40px 80px)">';
const browser = spawn(chrome, [
  `--remote-debugging-port=${PORT}`,
  `--user-data-dir=${mkdtempSync(join(tmpdir(), 'pinchwheel-'))}`,
  '--no-first-run', '--no-default-browser-check', '--start-maximized',
  `data:text/html,${encodeURIComponent(html)}`,
], { stdio: 'ignore' });

let failed = true;
try {
  let page;
  for (let i = 0; i < 60 && !page; i++) {
    await sleep(500);
    page = await fetch(`http://127.0.0.1:${PORT}/json`).then((r) => r.json())
      .then((all) => all.find((t) => t.type === 'page' && t.url.startsWith('data:'))).catch(() => {});
  }
  if (!page) throw new Error('browser did not start');
  const socket = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((ok, no) => { socket.onopen = ok; socket.onerror = no; });
  let id = 0;
  const waiting = new Map();
  socket.onmessage = ({ data }) => {
    const m = JSON.parse(data);
    waiting.get(m.id)?.(m.result);
  };
  const evaluate = (expression) => new Promise((done) => {
    waiting.set(++id, (r) => done(r.result.value));
    socket.send(JSON.stringify({ id, method: 'Runtime.evaluate', params: { expression, returnByValue: true } }));
  });

  await sleep(1500);
  const at = await evaluate(`({
    x: Math.round((screenX + innerWidth * 0.4) * devicePixelRatio),
    y: Math.round((screenY + outerHeight - innerHeight * 0.5) * devicePixelRatio) })`);
  await evaluate(`window.log = []; (function f(t) {
    const v = visualViewport;
    log.push([t, v.scale, v.offsetLeft]);
    requestAnimationFrame(f);
  })(performance.now())`);
  execFileSync('powershell', ['-NoProfile', '-Command',
    `Add-Type -AssemblyName System.Windows.Forms; [Windows.Forms.Cursor]::Position = [Drawing.Point]::new(${at.x}, ${at.y})`]);
  console.log(execFileSync(exe, ['--demo', ...options], { encoding: 'utf8' }));
  await sleep(500);

  const log = await evaluate('log');
  const width = await evaluate('innerWidth');
  const top = log.reduce((a, b) => (b[1] > a[1] ? b : a));
  let step = 1;
  for (let i = 1; i < log.length; i++) step = Math.max(step, log[i][1] / log[i - 1][1], log[i - 1][1] / log[i][1]);
  // The page point that stays still: offset = anchor * (1 - 1 / scale).
  const anchor = top[2] / (1 - 1 / top[1]) / width;
  const levels = new Set(log.map((l) => l[1].toFixed(3))).size;
  const end = log.at(-1)[1];
  console.log(`most zoom      ${top[1].toFixed(2)}x`);
  console.log(`after zoom out ${end.toFixed(2)}x`);
  console.log(`distinct zoom levels shown ${levels}`);
  console.log(`largest change in one frame ${((step - 1) * 100).toFixed(1)}%`);
  console.log(`zoom centre at ${(anchor * 100).toFixed(1)}% of the width, cursor at 40%`);
  const checks = {
    'zooms in': top[1] > 1.3,
    'zooms back out': end < 1.1,
    'is gradual': levels > 15 && step < 1.25,
    'centres on the cursor': Math.abs(anchor - 0.4) < 0.05,
  };
  for (const [name, ok] of Object.entries(checks)) console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}`);
  failed = !Object.values(checks).every(Boolean);
} catch (error) {
  console.error(error);
} finally {
  browser.kill();
}
process.exit(failed ? 1 : 0);
