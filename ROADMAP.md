# Roadmap

Mallee keeps the human in the loop while agents do the work: for one person on several machines, and
for teams. The same list, with what shipped, is the timeline at [mllee.dev/changelog](https://mllee.dev/changelog/).

## Next, in order

1. **Every machine in one place.** Shipped (#5): one stream per machine, `mallee connect`, and a home
   that lists the agents on all your machines together; a question from any of them shows up here. A
   machine on an older mallee is still asked the old way.
2. **Phone app.** Talk to your agents, start work and open projects. It connects straight to your
   machines over SSH or Tailscale, reading the same stream.
3. **Teams, on your own relay.** The same `mallee` binary run as a relay, joined with SSH keys. No
   accounts, no passwords.
4. **A hosted relay**, for teams that would rather not run one.

## Alongside

- **Review that reads in order.** Shipped: each change laid out in the order to read it (#9),
  side-by-side diffs beside the highlighted stream (#10), and an agent's first pass with
  `mallee review pass` (#11).
- **mallee design.** A canvas page, like notes. A design is a light `.mled` file of plain HTML and CSS,
  kept beside the notes in the git folder. Agents edit it directly, see it with `mallee design shot`, and
  answer comments pinned to elements. Shipped: the `.mled` format and its storage (#2), the commands
  for agents, `shot`, `comments` and `reply` (#3), and the canvas page: frames drawn live, comments
  pinned to elements, and a toolbar to select, edit text, add frames and copy as HTML, with which agent is
  editing which frame (#4).
- **Notes, further**, in the same quiet design. Shipped: the minimal look, comments inline under their
  line, and a bar when an agent saves a newer version while you read (#1).
- **Claude's plans in mallee.** Shipped (#33): a plan Claude puts up for review shows beside the
  conversation in full, with Start and comments on its lines.
- **Desktop app**, in gpui, around the same core (#12): a first window is drafted, on hold.
