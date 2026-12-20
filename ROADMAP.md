# Roadmap

Mallee keeps the human in the loop while agents do the work: for one person on several machines, and
for teams. The same list, with what shipped, is the timeline at [mllee.dev/changelog](https://mllee.dev/changelog/).

## Next, in order

1. **Every machine in one place.** One stream per machine, `mallee connect`, and a home that lists the
   agents on all your machines together. A question from any of them shows up here.
2. **Phone app.** Talk to your agents, start work and open projects. It connects straight to your
   machines over SSH or Tailscale, reading the same stream.
3. **Teams, on your own relay.** The same `mallee` binary run as a relay, joined with SSH keys. No
   accounts, no passwords.
4. **A hosted relay**, for teams that would rather not run one.

## Alongside

- **Review that reads in order.** Each change laid out in the order to read it, then syntax highlighting
  and side-by-side diffs, then an agent's first pass.
- **mallee design.** A canvas page, like notes. A design is a light `.mled` file of plain HTML and CSS,
  kept beside the notes in the git folder. Agents edit it directly, see it with `mallee design shot`, and
  answer comments pinned to elements.
- **Notes, further**, in the same quiet design.
- **Desktop app**, in gpui, around the same core.
