# Stacked changes

A big change reviews badly. Split it into layers, each a branch on the one below: the search API, then the results page on top of it. Reviewers read one small layer at a time, and the bottom one can merge while you're still writing the top.

## Start a stack

In the checkout, on the branch the stack builds on:

```sh
mallee stack new search-api       # a layer on the branch here, checked out here
# … commit the API …
mallee stack new search-ui        # a layer on search-api
# … commit the page …
```

Or press **Ctrl+Z** then **S** and **n** on the checked-out branch. Branch prefixes apply here too (see [Worktrees](worktrees.md#branch-prefix)).

![A stack: main, then search-api, then search-ui](../site/assets/screens/stack.png)

The stack reads base first. **●** marks the branch checked out here; **Parent** is the layer each builds on; **Ahead** counts its own commits.

## Move between layers

Select a layer and press **Enter**, or `mallee stack go search-api`. A layer checked out in another worktree opens there.

To give a layer its own agent, make it in a worktree of its own: `mallee stack new search-ui --worktree`.

## Change a lower layer

Fix the bottom layer, commit, then press **r** (or `mallee stack restack`). Each layer is rebased onto the one under it, so the top ones pick up the fix.

**i** inserts a new layer between the checked-out branch and its children. **x** twice takes a layer out: its branch stays, and what was on it moves onto its parent.

## Review each layer

**v** reviews the selected layer against its parent, so you read only what that layer adds.

## Open the pull requests

Press **p**, or run `mallee stack pr`. Mallee prints one `gh pr create` line per layer, base first, each based on the layer under it:

```sh
mallee stack pr
```

Push the branches and run those lines yourself. Mallee never pushes or opens pull requests.
