# Review a pull request

Mallee's review works on any change, not only your agents': a teammate's pull request, a range of commits, or what's uncommitted.

## Open it

You need the [GitHub CLI](https://cli.github.com) signed in (`gh auth login`). In the repository:

```sh
mallee review open --pr 42
```

Then press **Ctrl+R**. Or press **Ctrl+R** first and **O** to pick a pull request or an earlier review.

Other things you can review:

```sh
mallee review open                  # what's uncommitted here
mallee review open -r main..HEAD    # the commits on this branch
```

## Read it

| Key | Does |
| --- | --- |
| **J** **K** | Next, previous file |
| **]h** **[h** | Next, previous change |
| **n** **N** | Next, previous finding |
| **Tab** | File list or diff |
| **c** | Comment on the selected line |

## Get an agent's eye on it

Press **R** in the review, choose an agent and press **Enter**. This starts a fresh agent, just like `mallee review pass AGENT` in the shell. It files findings on their lines with `mallee review add` and leaves the code alone.

![A finding on a line](screens/finding.png)

Findings are suggestions: you resolve them or reopen them. The agent can reply to a finding or mark it addressed, but resolving and the verdict are yours:

```sh
mallee review resolve <id>
mallee review verdict approve        # or: changes, comment
```

## Send it back to GitHub

`mallee review submit` posts your review to the pull request through `gh`. Check `mallee review help` for every verb.
