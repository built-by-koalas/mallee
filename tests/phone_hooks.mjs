// Node 22.18+, tmux and a debug build. Exercise the installed hooks in a private test home.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';

const mallee = resolve(process.argv[2] ?? 'target/debug/mallee');
const home = realpathSync(mkdtempSync('/tmp/mallee-hooks-'));
const socket = join(home, 'mux');
const env = { PATH: process.env.PATH, HOME: home, XDG_CONFIG_HOME: join(home, 'config'),
  MALLEE_MUX_TMUX_SOCKET: socket, TERM: 'xterm-256color' };
const run = (cmd, ...args) => execFileSync(cmd, args, { cwd: home, env, input: '', encoding: 'utf8', timeout: 5000 }).trim();
const tmux = (...args) => run('tmux', '-S', socket, ...args);
function end() {
  try { tmux('kill-server'); } finally { rmSync(home, { recursive: true, force: true }); }
}
// a stopped run skips every finally
for (const stop of ['SIGINT', 'SIGTERM', 'SIGHUP']) process.on(stop, () => { try { end(); } finally { process.exit(1); } });
async function until(check, message) {
  for (let i = 0; i < 100; i++) {
    if (check()) return;
    await delay(20);
  }
  assert.fail(message);
}
try {
  run('git', 'init', '-q');
  run('git', '-c', 'user.name=t', '-c', 'user.email=t@t', 'commit', '-qm', 'init', '--allow-empty');
  for (const dir of ['.codex', 'config/opencode', '.pi/agent']) mkdirSync(join(home, dir), { recursive: true });
  run(mallee, 'hooks', 'on');
  const pane = tmux('-f', '/dev/null', 'new-session', '-dP', '-F', '#{pane_id}', '/bin/sh', '-c',
    String.raw`while :; do printf '\033[2J\033[HAllow?\n❯ 1. Yes\n  2. No\nEnter to select · ↑/↓ to navigate · Esc to cancel\n\033]2;%s\a' "$frame"; read -r frame; done`);
  const display = format => tmux('display', '-p', '-t', pane, format);
  tmux('set', '-pt', pane, '@mallee_worktree', home);
  process.env.TMUX = env.TMUX = socket + ',0,0';
  process.env.TMUX_PANE = env.TMUX_PANE = pane;
  delete process.env.MALLEE_MUX;
  const command = JSON.parse(readFileSync(join(home, '.codex/hooks.json'))).hooks.PermissionRequest[0].hooks[0].command;
  const plugin = await (await import(join(home, 'config/opencode/plugins/mallee-state.js'))).MalleeStatePlugin();
  await plugin.event({ event: { type: 'tui.session.select', properties: { sessionID: 'selected' } } });
  await until(() => display('#{@mallee_session}') === 'selected', 'opencode did not name the switched session');
  console.log('PASS opencode follows a selection before a new chat message');
  // opencode 2's window, told by its own shapes: where it is and the sessions it knows
  let at = { type: 'home' };
  const windows = (await import(join(home, 'config/opencode/plugins/mallee-window/tui.js'))).default;
  process.argv.push('--session', 'first');
  const stop = await windows.setup({ ui: { router: { current: () => at } }, data: { session: { get: id => id === 'unread' ? undefined : { id, parentID: { sub: 'first', deeper: 'sub' }[id] } } } });
  await until(() => display('#{@mallee_session}') === '', 'opencode 2 kept a session at its start page');
  await delay(600);
  assert.equal(display('#{@mallee_start}'), '', 'opencode 2 said a start page on its way to a session');
  for (const [id, named] of [['first', 'first'], ['deeper', 'first'], ['unread', ''], ['sub', 'first'], ['', ''], ['fresh', 'fresh']]) {
    at = id ? { type: 'session', sessionID: id } : { type: 'home' };
    if (id === 'deeper') await delay(600);
    await until(() => display('#{@mallee_session}') === named, 'opencode 2 did not name the session it went to: ' + id);
    await until(() => display('#{@mallee_start}') === (id ? '' : String(process.pid)), 'opencode 2 said its start page wrongly: ' + id);
  }
  // tmux not answering for a while
  const path = process.env.PATH;
  process.env.PATH = '/nowhere';
  at = { type: 'home' };
  await delay(600);
  process.env.PATH = path;
  await until(() => display('#{@mallee_session}') === '', 'opencode 2 left a session behind when tmux failed once');
  stop();
  console.log('PASS opencode 2 names the session its window shows, and none after /new');
  const pi = {};
  (await import(join(home, '.pi/agent/extensions/mallee-state.ts'))).default({ on: (event, f) => {
    const before = pi[event];
    pi[event] = before ? (...said) => { before(...said); return f(...said); } : f;
  } });
  const holds = (tokens, contextWindow) => ({ sessionManager: { getSessionId: () => 'pi-full' }, getContextUsage: () => ({ tokens, contextWindow, percent: null }) });
  for (const [event, tokens, most, said] of [['session_start', 0, 200000, '0 200000'], ['turn_start', 96000, 200000, '96000 200000'], ['model_select', 96000, 400000, '96000 400000'],
    ['session_compact', null, 400000, '0 400000'], ['agent_end', 1200.4, 400000, '1200 400000']]) {
    pi[event]({}, holds(tokens, most));
    await until(() => display('#{@mallee_context}') === said, 'pi did not say how full it is after ' + event);
  }
  // a pi that can't say it, or no longer: what it said last stays
  pi.turn_start({}, {});
  pi.turn_start({}, { getContextUsage: () => { throw new Error('gone'); } });
  await delay(100);
  assert.equal(display('#{@mallee_context}'), '1200 400000');
  pi.session_shutdown({ reason: 'new' }, {});
  await delay(100);
  assert.equal(display('#{@mallee_context}'), '1200 400000');
  pi.session_shutdown({ reason: 'quit' }, {});
  await until(() => display('#{@mallee_context}') === '', 'pi left its numbers on the pane it was in');
  console.log('PASS pi says how full its context is, and 0 while it does not know; and nothing once it is gone');
  for (const id of ['pi-first', 'pi-switched']) {
    pi.session_start({}, { sessionManager: { getSessionId: () => id } });
    await until(() => display('#{@mallee_session}') === id, 'pi did not name the active session');
  }
  console.log('PASS pi changes its session identity on switch');
  pi.agent_start();
  await until(() => display('#{@mallee_state}') === 'busy', 'pi did not start');
  const requests = {
    codex: () => run('/bin/sh', '-c', command),
    opencode: () => plugin.event({ event: { type: 'permission.asked' } }),
    pi: () => pi.ui_prompt_start(),
  };
  const prompt = () => {
    const id = JSON.parse(run(mallee, 'worktrees', '--json', '.', '--inbox'))[0].windows[0].inbox.prompt;
    assert.ok(id);
    return id;
  };
  for (const [agent, ask] of Object.entries(requests)) {
    tmux('set', '-pt', pane, '@mallee_agent', agent);
    const nextPrompt = async () => {
      const nonce = display('#{@mallee_permission}');
      await ask();
      await until(() => display('#{@mallee_permission}') !== nonce, agent + ' reused an earlier approval');
      return prompt();
    };
    const first = await nextPrompt();
    tmux('send-keys', '-t', pane, agent, 'Enter');
    await until(() => display('#{pane_title}') === agent, 'expected a repaint');
    assert.equal(prompt(), first, agent + ' lost a pending question on redraw');
    assert.notEqual(await nextPrompt(), first, agent + ' reused an earlier approval');
    console.log('PASS', agent, 'stable through redraw, fresh on identical re-ask');
  }
} finally {
  end();
}
