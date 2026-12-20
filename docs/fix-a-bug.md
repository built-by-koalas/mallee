# Fix a bug

The everyday loop: give the bug its own worktree, let an agent fix it, read what changed, send back what's wrong, and commit. Here, the shop's search returns every product when the query is empty.

## 1. Make a worktree for it

In the project, press **Ctrl+Z** then **N**. Type a branch name, `fix-empty-search`. **From** is `main`. Leave **With** on mallee, or pick an agent and type its first task there.

![The New worktree form](../site/assets/screens/new-worktree.png)

Press **Enter**. Mallee creates the checkout beside the project (here it takes the place name `sydney`) and opens it. The agent you start there can't touch your main checkout.

From a shell, the same in one line:

```sh
mallee worktree new fix-empty-search --from main --with claude --say "make an empty search return nothing, and test it"
```

## 2. Say what's wrong

Type the task and press **Enter**:

> make an empty search return nothing, and test it

A good task says what's wrong and how you'll know it's fixed. While the agent works you can keep typing: **Enter** steers it now, **Alt+Enter** waits for its turn to end, **Esc** stops it.

## 3. Watch it work

Every file it reads, every edit and every command appears in the conversation as it happens. Edits show as diffs.

![The finished conversation: the edits, the test run and the summary](../site/assets/screens/conversation.png)

**Ctrl+O** shows or hides tool calls. If you'd rather see the agent's own screen, press **Ctrl+Q** then **V**; **F12** comes back.

![Claude Code's own screen](../site/assets/screens/agent-terminal.png)

## 4. Review the change

Press **Ctrl+R**. The diff opens beside the conversation: **J** and **K** move between files, **n** between findings, **Tab** between the file list and the diff.

![Review beside the conversation](../site/assets/screens/review.png)

Select a line and press **c** to leave a comment. A finding sits on its line until it's resolved.

![A finding on a line](../site/assets/screens/finding.png)

## 5. Send it back

Press **F** in the review, or type `/fix` in the conversation. The agent gets every open finding, fixes them, and marks each one addressed. Read the diff again; resolve what's done, or reopen it.

## 6. Commit and hand it on

Ask the agent to commit (*"commit this with a clear message"*), or commit yourself in a shell (**Ctrl+Q** then **|** opens one beside you). Mallee never pushes and never opens pull requests; push and open the PR yourself, the way you always do.

When the branch is merged, remove the worktree: **Ctrl+Z** then **W**, select it, **d**. The branch stays.
