/**
 * LucidClip Safe Process Cleanup Helper
 *
 * Provides safe, guarded process tree termination.
 * Strictly enforces that unrelated processes are NEVER killed.
 */

import { spawnSync } from 'node:child_process';
import { getProcessOnPort } from './process-info.mjs';
import { waitUntilPortFree } from './port-detector.mjs';

const isWindows = process.platform === 'win32';

export function isProcessAlive(pid) {
  if (!pid || pid <= 1) return false;
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

function collectDescendants(pid, seen = new Set()) {
  if (!pid || pid <= 1 || seen.has(pid)) return [];
  seen.add(pid);

  const descendants = [];
  if (!isWindows) {
    try {
      const pgrep = spawnSync('pgrep', ['-P', String(pid)], {
        encoding: 'utf8',
        stdio: ['ignore', 'pipe', 'ignore'],
      });
      if (pgrep.stdout) {
        for (const line of pgrep.stdout.split('\n')) {
          const childPid = parseInt(line.trim(), 10);
          if (!isNaN(childPid) && childPid > 1) {
            descendants.push(...collectDescendants(childPid, seen));
          }
        }
      }
    } catch {
      // ignore
    }
  }
  descendants.push(pid);
  return descendants;
}

/**
 * Sends a termination signal to a process tree safely (graceful SIGTERM by default).
 * @param {number} pid
 * @param {{ signal?: NodeJS.Signals }} [options]
 * @returns {boolean}
 */
export function killProcessTree(pid, { signal = 'SIGTERM' } = {}) {
  if (!pid || pid <= 1) return false;

  if (isWindows) {
    try {
      const args = signal === 'SIGKILL' ? ['/pid', String(pid), '/f', '/t'] : ['/pid', String(pid), '/t'];
      const res = spawnSync('taskkill', args, {
        stdio: 'ignore',
        windowsHide: true,
      });
      return res.status === 0;
    } catch {
      return false;
    }
  }

  const targets = collectDescendants(pid);
  for (const targetPid of targets) {
    try {
      process.kill(targetPid, signal);
    } catch {
      // Process already exited
    }
  }

  return true;
}

/**
 * Gracefully terminates a process tree using SIGTERM first, waits asynchronously
 * for processes to exit, and escalates to SIGKILL only if still alive.
 * @param {number} pid
 * @param {{ graceMs?: number }} [options]
 * @returns {Promise<{ exited: boolean, escalated: boolean }>}
 */
export async function terminateProcessTreeGracefully(pid, { graceMs = 1500 } = {}) {
  if (!pid || pid <= 1 || !isProcessAlive(pid)) {
    return { exited: true, escalated: false };
  }

  if (isWindows) {
    killProcessTree(pid, { signal: 'SIGTERM' });
    const deadline = Date.now() + graceMs;
    while (Date.now() < deadline) {
      if (!isProcessAlive(pid)) {
        return { exited: true, escalated: false };
      }
      await new Promise((resolve) => setTimeout(resolve, 50));
    }
    killProcessTree(pid, { signal: 'SIGKILL' });
    return { exited: !isProcessAlive(pid), escalated: true };
  }

  const targets = collectDescendants(pid);
  killProcessTree(pid, { signal: 'SIGTERM' });

  const deadline = Date.now() + graceMs;
  while (Date.now() < deadline) {
    if (!targets.some((targetPid) => isProcessAlive(targetPid))) {
      return { exited: true, escalated: false };
    }
    await new Promise((resolve) => setTimeout(resolve, 50));
  }

  const remaining = targets.filter((targetPid) => isProcessAlive(targetPid));
  if (remaining.length === 0) {
    return { exited: true, escalated: false };
  }

  for (const targetPid of remaining) {
    try {
      process.kill(targetPid, 'SIGKILL');
    } catch {
      // Process exited before SIGKILL
    }
  }

  await new Promise((resolve) => setTimeout(resolve, 100));
  return {
    exited: !targets.some((targetPid) => isProcessAlive(targetPid)),
    escalated: true,
  };
}

/**
 * Attempts to safely clean up an occupied port IF AND ONLY IF
 * the process belongs to an orphaned LucidClip / Vite session.
 *
 * @param {number} port
 * @param {{ force?: boolean, graceMs?: number }} options
 * @returns {Promise<{ cleaned: boolean, escalated?: boolean, reason?: string, process?: object }>}
 */
export async function safeCleanupOccupiedPort(port, { force = false, graceMs = 1500 } = {}) {
  const info = getProcessOnPort(port);

  if (!info.occupied || !info.process?.pid) {
    return { cleaned: false, reason: 'port_free' };
  }

  const proc = info.process;

  // STRICT SAFETY GUARD: Never kill self or parent process!
  if (proc.pid === process.pid || proc.pid === process.ppid) {
    return {
      cleaned: false,
      reason: 'protected_self_process',
      process: proc,
    };
  }

  // STRICT SAFETY GUARD: Never kill unrelated processes!
  if (!proc.isLucidClip) {
    return {
      cleaned: false,
      reason: 'unrelated_process',
      process: proc,
    };
  }

  if (!force) {
    return {
      cleaned: false,
      reason: 'requires_force',
      process: proc,
    };
  }

  console.log(
    `[LucidClip] Safely stopping previous LucidClip development process (PID ${proc.pid})...`
  );

  const term = await terminateProcessTreeGracefully(proc.pid, { graceMs });
  const isFree = await waitUntilPortFree(port, 3000, 100);

  return {
    cleaned: isFree,
    escalated: term.escalated,
    reason: isFree ? 'success' : 'failed_to_free',
    process: proc,
  };
}
