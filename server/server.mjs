import { createServer } from 'node:http';
import { readFile, watchFile, unwatchFile } from 'node:fs';
import { resolve } from 'node:path';

const port = Number(process.env.PORT || 8080);
const updateFile = resolve(process.env.UPDATE_FILE || '/srv/releases/relay-update.json');
const maxClients = Number(process.env.MAX_CLIENTS || 4096);
const heartbeatMs = 20_000;
const clients = new Set();
let manifest = null;
let manifestRaw = '';

function loadManifest() {
  return new Promise((done) => {
    readFile(updateFile, 'utf8', (error, value) => {
      if (error) return done(null);
      try {
        const parsed = JSON.parse(value);
        if (!parsed || typeof parsed.version_code !== 'number' || typeof parsed.version_name !== 'string') {
          return done(null);
        }
        done({ parsed, raw: JSON.stringify(parsed) });
      } catch {
        done(null);
      }
    });
  });
}

function writeEvent(response, raw) {
  response.write(`event: release\ndata: ${raw}\n\n`);
}

function broadcast(raw) {
  for (const response of clients) {
    try { writeEvent(response, raw); } catch { clients.delete(response); }
  }
}

async function refresh() {
  const next = await loadManifest();
  if (!next) return;
  const changed = next.raw !== manifestRaw;
  manifest = next.parsed;
  manifestRaw = next.raw;
  if (changed) broadcast(manifestRaw);
}

watchFile(updateFile, { interval: 2_000 }, refresh);

const server = createServer(async (request, response) => {
  const url = new URL(request.url || '/', 'http://localhost');
  if (request.method !== 'GET') {
    response.writeHead(405, { Allow: 'GET' }).end();
    return;
  }
  if (url.pathname === '/health') {
    response.writeHead(200, { 'Content-Type': 'application/json', 'Cache-Control': 'no-store' });
    response.end(JSON.stringify({ ok: true, clients: clients.size, release: manifest?.version_code ?? null }));
    return;
  }
  if (url.pathname !== '/events') {
    response.writeHead(404).end();
    return;
  }
  if (clients.size >= maxClients) {
    response.writeHead(503, { 'Retry-After': '60' }).end();
    return;
  }
  response.writeHead(200, {
    'Content-Type': 'text/event-stream; charset=utf-8',
    'Cache-Control': 'no-cache, no-store, must-revalidate',
    'Connection': 'keep-alive',
    'X-Accel-Buffering': 'no',
    'X-Content-Type-Options': 'nosniff',
  });
  response.write('retry: 5000\n\n');
  if (manifestRaw) writeEvent(response, manifestRaw);
  clients.add(response);
  const heartbeat = setInterval(() => {
    try { response.write(`: heartbeat ${Date.now()}\n\n`); } catch { cleanup(); }
  }, heartbeatMs);
  const cleanup = () => {
    clearInterval(heartbeat);
    clients.delete(response);
  };
  request.on('close', cleanup);
  request.on('error', cleanup);
});

await refresh();
server.listen(port, '0.0.0.0', () => {
  console.log(`relay-update-push listening on :${port}`);
});

const shutdown = () => {
  for (const response of clients) {
    try { response.end(); } catch { /* closed */ }
  }
  unwatchFile(updateFile);
  server.close(() => process.exit(0));
};
process.on('SIGTERM', shutdown);
process.on('SIGINT', shutdown);
