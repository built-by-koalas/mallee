import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";

// Give xterm's generated font and colour rules this page's style nonce only.
export function attach(element: HTMLElement, frame=false) {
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
  const activate=(event:MouseEvent,url:string)=>{
    if((event.metaKey||event.ctrlKey)&&/^https?:\/\//i.test(url))window.open(url,"_blank","noopener,noreferrer");
  };
  const term = new Terminal({
    documentOverride, fontSize: 13, fontFamily: frame?getComputedStyle(element).getPropertyValue("--mono"):"Menlo, monospace", cursorBlink: true,
    // xterm scales the measured Plex Mono cell (17px at 13px), not the font size.
    ...(frame&&{lineHeight:20/17,scrollback:5000,screenReaderMode:true,linkHandler:{activate}}),
    theme: { background: frame?"#181b1d":"#101214", foreground: "#e3e6e9", cursor: "#47cabe" },
  });
  const fit = new FitAddon();
  term.loadAddon(fit);
  term.open(element);
  if(frame){
    term.textarea?.setAttribute("aria-label","Terminal. Every key goes to it. Control Q goes back to the thread.");
    term.attachCustomKeyEventHandler(e=>!(e.metaKey&&["KeyC","KeyV","KeyK"].includes(e.code)));
    term.registerLinkProvider({provideLinks(y,done){
      const line=term.buffer.active.getLine(y-1)?.translateToString(true)??"";
      done([...line.matchAll(/https?:\/\/[^\s<>"']+/gi)].map(m=>({
        text:m[0],activate,range:{start:{x:m.index+1,y},end:{x:m.index+m[0].length,y}}
      })));
    }});
  }
  fit.fit();
  term.focus();
  const observer = new ResizeObserver(() => { if (element.clientWidth) fit.fit(); });
  observer.observe(element);
  return { term, dispose() { observer.disconnect(); term.dispose(); } };
}
