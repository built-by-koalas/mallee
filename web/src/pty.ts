import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";

// Give xterm's generated font and colour rules this page's style nonce only.
export function attach(element: HTMLElement) {
  const nonce = document.querySelector<HTMLScriptElement>("script[nonce]")?.nonce;
  const documentOverride = new Proxy(document, {
    get(doc, key) {
      if (key === "createElement") return (tag: string) => {
        const node = doc.createElement(tag);
        if (nonce && node instanceof HTMLStyleElement) node.nonce = nonce;
        return node;
      };
      const value = Reflect.get(doc, key, doc);
      return typeof value === "function" ? value.bind(doc) : value;
    },
  });
  const term = new Terminal({
    documentOverride, fontSize: 13, fontFamily: "Menlo, monospace", cursorBlink: true,
    theme: { background: "#101214", foreground: "#e3e6e9", cursor: "#47cabe" },
  });
  const fit = new FitAddon();
  term.loadAddon(fit);
  term.open(element);
  fit.fit();
  term.focus();
  const observer = new ResizeObserver(() => { if (element.clientWidth) fit.fit(); });
  observer.observe(element);
  return { term, dispose() { observer.disconnect(); term.dispose(); } };
}
