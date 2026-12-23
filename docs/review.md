# Review

Mallee has code review built in: the files, the diff and findings, next to the conversation that made them.

## Open a review

Press **Ctrl+R**. It reviews the uncommitted changes in this checkout. **O** picks another review or a pull request.

![Review beside the conversation](screens/review.png)

From a shell:

```sh
mallee review open                 # uncommitted changes
mallee review open -r main..HEAD   # a range of commits
mallee review open --pr 42         # a pull request (needs gh signed in)
```

## Read a large one in parts

A review of eight files or more is split into named parts, unless all of it would be a single part. If an agent wrote a reading path for the review, the parts are the agent's. Otherwise mallee makes them from the folders, with tests and deleted files in parts of their own.

| Key | Does |
| --- | --- |
| **]p** **[p** | Next or previous place to read, across parts |
| **W** | Show or hide the parts. In a small window it opens them as a list: **Enter** goes to one |

Each part shows its added and removed lines, its open findings and how many of its files you have read. Below 88 columns or 30 rows you see only the part you are in.

## Read it

Move as you would in vim:

| Key | Does |
| --- | --- |
| **j** **k** or **↑** **↓** | Down and up |
| **l** or **Enter** | Open a file or folder; **h** goes back out |
| **Tab** | Switch between the file list and the diff |
| **J** **K** | Next or previous file |
| **n** **N** | Next or previous finding |
| **]h** **[h**, **]f** **[f** | Next or previous change, file |
| **R** | Choose an agent for a first pass. **Enter** starts it on the review in front of you. **Esc** cancels. |
| **s** | Switch between one stream and side by side. Mallee remembers your choice across sessions. |
| **F** | Send the findings to the agent to fix |
| **q** or **Esc** | Leave the review |

**Ctrl+Alt+H** goes to the conversation and **Ctrl+Alt+L** back to the review. Below 96 columns the review takes the whole width.

Drag the line between the conversation and the review, or between files and diff, to resize them.

### The files

Changed files stand in their folders, each with its added and removed lines. Folders that hold only one folder are joined in one row. Where the review has a reading path, each file's stops stand under it, each with why it is one; a click goes there. The right sidebar's **Changes** shows the same tree, once for what is not committed and once for what is.

| Key | Does |
| --- | --- |
| **t** | Hide the files, or show them. Below 88 columns they lie over the diff |
| **←** **→** | Fold, unfold a folder |
| **z** | Fold or unfold all |
| **/** | Filter by name |

**←** **→**, **z** and **/** work while the files have the keys; **Tab** goes there.

## Comment and send it back

Select a line and press **c** to comment. **Esc** puts it aside, and **c** goes on with it. A reply put aside waits on its finding the same way. Then type `/fix` in the conversation to send what the review found to the agent.

Agents file and answer findings themselves with `mallee review` (`mallee review help` lists every verb): an agent can **add** a finding, **reply** to one, or mark it **addressed**. Resolving findings and giving the verdict stay yours:

```sh
mallee review resolve <id>
mallee review verdict approve      # or: changes, comment
```

If a file changes under your comment, select the refreshed line and press **c** to get your words back. Reviews are kept in the repository's Git directory, shared by its worktrees.
