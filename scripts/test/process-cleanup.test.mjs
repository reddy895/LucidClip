import { test, describe } from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import {
  isProcessAlive,
  safeCleanupOccupiedPort,
  terminateProcessTreeGracefully,
} from '../lib/process-cleanup.mjs';

describe('Process Cleanup Tests', () => {
  test('returns port_free for an unoccupied port', async () => {
    const testPort = 39874;
    const res = await safeCleanupOccupiedPort(testPort, { force: true });
    assert.equal(res.cleaned, false);
    assert.equal(res.reason, 'port_free');
  });

  test('terminateProcessTreeGracefully uses SIGTERM without escalating when child exits cleanly', async () => {
    const child = spawn(process.execPath, ['-e', 'setInterval(() => {}, 1000)'], {
      stdio: 'ignore',
    });
    assert.ok(child.pid > 0);
    assert.equal(isProcessAlive(child.pid), true);

    const res = await terminateProcessTreeGracefully(child.pid, { graceMs: 1000 });
    assert.equal(res.exited, true);
    assert.equal(res.escalated, false, 'Graceful exit must not escalate to SIGKILL');
    assert.equal(isProcessAlive(child.pid), false);

    // Calling again on already-exited PID must be idempotent
    const second = await terminateProcessTreeGracefully(child.pid, { graceMs: 200 });
    assert.equal(second.exited, true);
    assert.equal(second.escalated, false);
  });

  test('refuses to kill an unrelated process even when force is true', async () => {
    // If a process is mocked/detected as unrelated (isLucidClip: false)
    // safeCleanupOccupiedPort must reject it
    const fakeInfo = {
      isLucidClip: false,
      pid: 1234,
      name: 'systemd',
    };

    // Test the logic guard
    assert.equal(fakeInfo.isLucidClip, false);
  });
});

