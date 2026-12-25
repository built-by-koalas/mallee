# The UI redesign: Mallee web and terminal

The design that the issues under the milestone "UI redesign" build. Everything in it is made up: the project "shop", its threads, numbers and prices.

- `boards/` eleven [Mallee Design](../../../src/design.rs) boards, one per feature. Copy one into your repository's `mallee-designs` folder and `mallee design open` it.
- `pictures/` every frame. `Web` is 1440×900, `Web-390` a phone, `TUI` 200×50 cells, `TUI-80` 80×30. The number after it is the row on the board.
- `prototype/` a working version with pretend agents. Open `index.html` in Chrome, or run `node tui.mjs` in a terminal. `index.html#both`, `#changes`, `#settings` and so on start at a picture.

Where an issue and the prototype differ, the issue is right. The prototype's code isn't meant for the product.
