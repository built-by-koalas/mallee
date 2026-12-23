# Mallee, the next version

Mallee in the browser now shows who is done, and messages that wait follow more reliably.

## Install or update

```sh
curl -fsSL https://raw.githubusercontent.com/built-by-koalas/mallee/main/install.sh | sh
```

If you already have mallee, `mallee update` works too. On Debian, Ubuntu or Fedora, install the new `mallee` and `mallee-desktop` packages together.

**Then close and open mallee once.** One that is still open goes on as the old version. If you use mallee in the browser, run `mallee web` again.

## What you will notice

- **The browser's Inbox shows who is done**, also when no terminal is open. Once you have looked at the thread, in the browser or in the terminal, it leaves the Inbox.
- **A helper that is done no longer shows in the Inbox**, in the terminal or in the browser: the agent that started it reads what it did. One that asks you something still shows.
- **Esc in claude's own screen holds what waits.** If you stopped claude there, a waiting message could still go out by itself. Now it waits until you send something.
- **The next message follows after a very short turn too.** If the agent was done almost at once, the messages behind it could stay until you pressed **Send now**. This also happened with the first message you sent after a Stop. Rarely, one still needs **Send now**.
- **New thread says who isn't signed in.** The agent's name has "(not signed in)" beside it, and mallee doesn't suggest it while you have another. An agent you install while the page is open appears there without loading the page again.
- **A closed question no longer keeps an old warning.** If you answered in the terminal just before the browser, the page could go on saying that the agent hadn't taken your answer yet.

## Good to know

- **The browser shows who is done for claude, codex, pi and opencode 1**, with mallee's hooks on and, in codex, trusted. It doesn't show it for agy, grok and opencode 2.
- **A very short turn may not show as done.** This can happen if it took less than about 2 seconds.
- **"(not signed in)" can be wrong** for a claude that gets its key another way. You can choose it all the same.
- **We recommend Chrome.** In Safari a new mallee tab may stay empty. Load it again.
- [Docs](https://github.com/built-by-koalas/mallee/blob/main/docs/index.md) · [Troubleshooting](https://github.com/built-by-koalas/mallee/blob/main/docs/troubleshooting.md) · [MIT license](https://github.com/built-by-koalas/mallee/blob/main/LICENSE)
