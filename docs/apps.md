# Local apps

From a checkout, try the two-page Notebook.

```sh
mallee apps inspect examples/apps/notebook
mallee apps install examples/apps/notebook --grant
mallee apps list
```

Open Apps in the sidebar. In the terminal, use left and right to switch apps and up and down to switch pages. The browser address for Reports is /apps/notebook/reports.

An app folder contains a regular mallee.toml. Version 1 uses lowercase letters, digits, underscores and hyphens in IDs. The entry names a page. Inspect the permissions before granting them. Installation snapshots the definition without running it. Changes take effect with `mallee apps update <folder> --grant`. A missing folder does not break the installed snapshot.

`mallee apps remove notebook` hides the app. The registry and private state live in apps.sqlite under the Mallee configuration directory. Reinstall from the original path to reconnect. Give a copy its own ID and folder for a fresh installation. Share only the definition.
