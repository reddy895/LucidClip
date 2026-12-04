import { test, describe } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';

const __filename = fileURLToPath(import.meta.url);
const rootDir = path.resolve(path.dirname(__filename), '../..');
const requireFromFrontend = createRequire(path.join(rootDir, 'frontend/package.json'));

async function loadKeyboardModule() {
  const ts = requireFromFrontend('typescript');
  const source = fs.readFileSync(path.join(rootDir, 'frontend/src/utils/keyboard.ts'), 'utf8');
  const output = ts.transpileModule(source, {
    compilerOptions: {
      module: ts.ModuleKind.ESNext,
      target: ts.ScriptTarget.ES2022,
    },
    fileName: 'frontend/src/utils/keyboard.ts',
  }).outputText;
  return import(`data:text/javascript;base64,${Buffer.from(output).toString('base64')}`);
}

describe('Frontend Shortcut Registry and Conflict Detection Tests', () => {
  test('isShortcutMatch accurately matches modifiers and keys without false positives', async () => {
    const kb = await loadKeyboardModule();

    const makeEvent = (overrides) => ({
      ctrlKey: false,
      shiftKey: false,
      altKey: false,
      metaKey: false,
      key: '',
      code: '',
      ...overrides,
    });

    assert.equal(
      kb.isShortcutMatch(makeEvent({ ctrlKey: true, key: 'p' }), 'Ctrl+P'),
      true
    );
    assert.equal(
      kb.isShortcutMatch(makeEvent({ ctrlKey: true, shiftKey: true, key: 'P' }), 'Ctrl+P'),
      false,
      'Extra Shift modifier must not match Ctrl+P'
    );
    assert.equal(
      kb.isShortcutMatch(
        makeEvent({ ctrlKey: true, shiftKey: true, key: ' ', code: 'Space' }),
        kb.APP_SHORTCUTS.QUICK_ACCESS_DEFAULT
      ),
      true
    );
    assert.equal(
      kb.isShortcutMatch(
        makeEvent({ ctrlKey: true, key: '\\', code: 'Backslash' }),
        kb.APP_SHORTCUTS.TOGGLE_PREVIEW
      ),
      true
    );
  });

  test('normalizeShortcut and findShortcutConflicts catch alias and casing duplicates', async () => {
    const kb = await loadKeyboardModule();

    assert.equal(kb.normalizeShortcut('shift+control+v'), 'Ctrl+Shift+V');
    assert.equal(kb.normalizeShortcut('CommandOrControl+p'), 'Ctrl+P');

    const conflicts = kb.findShortcutConflicts({
      historyPopup: 'CommandOrControl+Shift+V',
      quickAccess: 'ctrl+shift+v',
      toggleSidebar: 'Ctrl+B',
    });

    assert.equal(conflicts.length, 1);
    assert.equal(conflicts[0].shortcut, 'Ctrl+Shift+V');
    assert.deepEqual(conflicts[0].actions, ['historyPopup', 'quickAccess']);
  });
});
