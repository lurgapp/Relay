import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawn } from 'node:child_process';

test('health endpoint reports the public release', async () => {
  const dir = await mkdtemp(join(tmpdir(), 'relay-push-'));
  const updateFile = join(dir, 'update.json');
  await writeFile(updateFile, JSON.stringify({ version_code: 7, version_name: '1.0.7' }));
  const port = 18000 + Math.floor(Math.random() * 1000);
  const child = spawn(process.execPath, ['server.mjs'], {
    cwd: new URL('.', import.meta.url).pathname,
    env: { ...process.env, PORT: String(port), UPDATE_FILE: updateFile },
    stdio: 'ignore',
  });
  try {
    let body;
    for (let attempt = 0; attempt < 40; attempt += 1) {
      try {
        const response = await fetch(`http://127.0.0.1:${port}/health`);
        if (response.ok) { body = await response.json(); break; }
      } catch { /* wait */ }
      await new Promise((done) => setTimeout(done, 50));
    }
    assert.equal(body.ok, true);
    assert.equal(body.release, 7);
  } finally {
    child.kill('SIGTERM');
  }
});
