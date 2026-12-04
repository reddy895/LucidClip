#!/usr/bin/env node

/**
 * LucidClip Unified Development Launcher
 *
 * Launches the Tauri desktop application with the Vite frontend.
 * Validates configuration and detects port conflicts before starting processes.
 */

import { spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import {
  DEV_SERVER_PORT,
  DEV_SERVER_URL,
  validatePortConfig,
} from './lib/config.mjs';
import { isPortAvailable } from './lib/port-detector.mjs';
import { getProcessOnPort } from './lib/process-info.mjs';
import { formatPortConflictError } from './lib/error-reporter.mjs';
import {
  safeCleanupOccupiedPort,
  killProcessTree,
  terminateProcessTreeGracefully,
  isProcessAlive,
} from './lib/process-cleanup.mjs';

const __filename = fileURLToPath(import.meta.url);
const rootDir = path.resolve(path.dirname(__filename), '..');
const backendDir = path.join(rootDir, 'backend');
const frontendDir = path.join(rootDir, 'frontend');
const isWindows = process.platform === 'win32';

function fail(message) {
  console.error(`\n[LucidClip] ${message}\n`);
  process.exit(1);
}

function commandAvailable(command) {
  const result = spawnSync(command, ['--version'], {
    stdio: 'ignore',
    shell: isWindows,
  });
  return !result.error && result.status === 0;
}

function requireFile(filePath, hint) {
  if (!fs.existsSync(filePath)) {
    fail(`Missing ${filePath}.\n${hint}`);
  }
}

async function main() {
  console.log('----------------------------------------------------');
  console.log(' LucidClip Desktop Development Launcher');
  console.log(' Starting Vite frontend & Tauri 2 backend...');
  console.log('----------------------------------------------------\n');

  requireFile(
    path.join(frontendDir, 'package.json'),
    'The frontend workspace must live inside this repository. Run `npm install` from the repository root.'
  );
  requireFile(
    path.join(backendDir, 'Cargo.toml'),
    'The Rust backend is missing. Restore the `backend` directory before starting the application.'
  );
  requireFile(
    path.join(backendDir, 'tauri.conf.json'),
    'The Tauri configuration is missing from `backend/tauri.conf.json`.'
  );

  if (!commandAvailable(isWindows ? 'npm.cmd' : 'npm')) {
    fail('npm is not available on PATH. Install Node.js 20+ from https://nodejs.org and reopen the terminal.');
  }
  if (!commandAvailable(isWindows ? 'cargo.exe' : 'cargo')) {
    fail('cargo is not available on PATH. Install the Rust toolchain from https://rustup.rs and reopen the terminal.');
  }
  if (!commandAvailable(isWindows ? 'rustc.exe' : 'rustc')) {
    fail('rustc is not available on PATH. Install the Rust toolchain from https://rustup.rs and reopen the terminal.');
  }

  // 1. Validate that Vite and Tauri port configurations match
  const portConfig = validatePortConfig();
  if (!portConfig.valid) {
    fail(`Configuration error.\n${portConfig.errors.join('\n')}`);
  }

  // 2. Parse command-line flags
  const rawArgs = process.argv.slice(2);
  if (rawArgs.includes('--help') || rawArgs.includes('-h')) {
    console.log('Usage: npm run dev [-- --clean] [-- --dry-run] [tauri dev args...]');
    console.log('  --clean     Gracefully stop an orphaned LucidClip dev server on port 1420');
    console.log('  --dry-run   Validate layout, ports, and port 1420 availability without launching');
    process.exit(0);
  }
  const wantsClean = rawArgs.includes('--clean') || rawArgs.includes('--force');
  const isDryRun = rawArgs.includes('--dry-run') || rawArgs.includes('--check');
  const tauriArgs = ['dev', ...rawArgs.filter((arg) =>
    arg !== '--clean' && arg !== '--force' && arg !== '--dry-run' && arg !== '--check'
  )];

  // 3. Pre-flight check: Detect port 1420 availability before launching Tauri
  const portStatus = await isPortAvailable(DEV_SERVER_PORT);

  if (!portStatus.available) {
    if (wantsClean) {
      console.log(`[LucidClip] Port ${DEV_SERVER_PORT} is busy. Attempting safe cleanup (--clean)...`);
      const cleanupResult = await safeCleanupOccupiedPort(DEV_SERVER_PORT, { force: true });
      if (cleanupResult.cleaned) {
        console.log(`[LucidClip] Successfully freed port ${DEV_SERVER_PORT}.\n`);
      } else {
        const conflict = getProcessOnPort(DEV_SERVER_PORT);
        console.error(formatPortConflictError(conflict));
        process.exit(1);
      }
    } else {
      // Diagnostic information and actionable error
      const conflict = getProcessOnPort(DEV_SERVER_PORT);
      console.error(formatPortConflictError(conflict));
      process.exit(1);
    }
  }

  const tauriBinary = path.join(
    rootDir,
    'node_modules',
    '.bin',
    isWindows ? 'tauri.cmd' : 'tauri'
  );
  if (!fs.existsSync(tauriBinary)) {
    fail('The Tauri CLI is not installed. Run `npm install` from the repository root first.');
  }

  if (isDryRun) {
    console.log('[LucidClip] Pre-flight verification passed in dry-run mode.');
    console.log(`[LucidClip] Dev server port ${DEV_SERVER_PORT} is available.`);
    process.exit(0);
  }

  console.log(`[LucidClip] Repository: ${rootDir}`);
  console.log(`[LucidClip] Tauri app:  ${backendDir}`);
  console.log(`[LucidClip] Frontend:   ${frontendDir}`);
  console.log(`[LucidClip] Dev Server: ${DEV_SERVER_URL}`);
  console.log(`[LucidClip] Node:       ${process.versions.node}\n`);

  const child = spawn(tauriBinary, tauriArgs, {
    cwd: backendDir,
    stdio: 'inherit',
    shell: isWindows,
    detached: !isWindows,
    env: {
      ...process.env,
      RUST_BACKTRACE: process.env.RUST_BACKTRACE || '1',
    },
  });

  let childExited = false;
  let cleanupPromise = null;

  function cleanupLeftoverDevServerSync() {
    const info = getProcessOnPort(DEV_SERVER_PORT);
    if (info.occupied && info.process?.isLucidClip && info.process?.pid) {
      killProcessTree(info.process.pid, { signal: 'SIGTERM' });
    }
  }

  async function cleanupAll(signal = 'SIGTERM') {
    if (cleanupPromise) return cleanupPromise;

    cleanupPromise = (async () => {
      if (child.pid && !childExited && isProcessAlive(child.pid)) {
        if (!isWindows) {
          try {
            process.kill(-child.pid, signal);
          } catch {
            // Fall through to process tree termination
          }
        }
        await terminateProcessTreeGracefully(child.pid, { graceMs: 1500 });
      }

      const leftover = getProcessOnPort(DEV_SERVER_PORT);
      if (leftover.occupied && leftover.process?.isLucidClip && leftover.process?.pid) {
        await safeCleanupOccupiedPort(DEV_SERVER_PORT, { force: true, graceMs: 1200 });
      }
    })();

    return cleanupPromise;
  }

  async function terminate(signal = 'SIGINT') {
    await cleanupAll(signal);
    process.exit(0);
  }

  for (const signal of ['SIGINT', 'SIGTERM', 'SIGHUP']) {
    process.on(signal, () => {
      void terminate(signal);
    });
  }

  process.on('exit', () => {
    if (child.pid && !childExited && isProcessAlive(child.pid)) {
      killProcessTree(child.pid, { signal: 'SIGTERM' });
    }
    cleanupLeftoverDevServerSync();
  });

  process.on('uncaughtException', (err) => {
    console.error('[LucidClip] Uncaught exception in launcher:', err);
    void terminate('SIGTERM');
  });

  child.on('error', async (err) => {
    childExited = true;
    await cleanupAll('SIGTERM');
    fail(`Failed to start the Tauri process: ${err.message}`);
  });

  child.on('close', async (code, signal) => {
    childExited = true;
    await cleanupAll('SIGTERM');
    if (code !== 0 && !signal) {
      console.warn(`[LucidClip] Development session exited with status ${code}.`);
    }
    process.exit(code ?? 0);
  });
}

main().catch((err) => {
  console.error('[LucidClip] Fatal error in development launcher:', err);
  process.exit(1);
});
