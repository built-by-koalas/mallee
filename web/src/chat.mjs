// The browser checks were written for Chat: each page starts as one of a person who chose it (Canvas is the default).
export function inChat(browser) {
  for (const make of ["newPage", "newContext"]) {
    const raw = browser[make].bind(browser);
    // (for a rule about one who has chosen nothing)
    if (make === "newPage") browser.fresh = raw;
    browser[make] = async (...of) => {
      const made = await raw(...of);
      await made.addInitScript(() => { if (!localStorage.getItem("mallee-mode")) localStorage.setItem("mallee-mode", "chat"); });
      return made;
    };
  }
  return browser;
}
