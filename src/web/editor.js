// The editor has an opaque origin, no session key and no network access.
if (parent !== window) {
  const {port1: port, port2} = new MessageChannel();
  parent.postMessage("note-editor-ready", location.origin, [port2]);
  const draw = note => {
    document.querySelector("#title").textContent = note.title;
    document.documentElement.style.setProperty("--accent",note.accent);
    if (!quill) {
      makeEditor(note, () => port.postMessage({body:toMd()}), () => {});
      quill.root.setAttribute("aria-label","Note text");
      quill.root.addEventListener("click", choose);
      quill.root.addEventListener("keyup", event => {
        if (event.key === "ArrowUp" || event.key === "ArrowDown") choose();
      });
    } else load(note.body,note.title);
    quill.enable(!note.old);
  };
  function choose() {
    const range = quill.getSelection();
    if(!range)return;
    const line = quill.getLine(range.index)[0];
    if(!line)return;
    document.querySelector(".chosen")?.classList.remove("chosen");
    line.domNode.classList.add("chosen");
    port.postMessage({line:quill.getText(0,range.index).split("\n").length});
  }
  port.onmessage=({data})=>{
    if(data.clear)document.querySelector(".chosen")?.classList.remove("chosen");
    else draw(data);
  };
}
