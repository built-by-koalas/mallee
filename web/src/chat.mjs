// The browser checks were written for Chat: each page starts as one of a person who chose it (Canvas is the default).
export function inChat(browser) {
  const context = browser.newContext.bind(browser);
  for (const make of ["newPage", "newContext"]) {
    const raw = browser[make].bind(browser);
    browser[make] = async (...of) => {
      const made = await raw(...of);
      await made.addInitScript(() => { if (!localStorage.getItem("mallee-mode")) localStorage.setItem("mallee-mode", "chat"); });
      return made;
    };
  }
  // (for a rule about one who has chosen nothing. Not by `newPage`: that goes through `newContext`, which says Chat)
  browser.fresh = async () => (await context()).newPage();
  return browser;
}
