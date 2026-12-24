import { Icon } from "./Marks.tsx";
import { Tip } from "./ui/Tip.tsx";
import { useState } from "preact/hooks";

/** Puts it on the clipboard, and says so. */
export function Copy({ text, says, look = "b", named, sign = false }: { text: string; says: string; look?: string; /** for a screen reader, where `says` alone is one of many */ named?: string; /** shown as the copy sign, its words on hover */ sign?: boolean }) {
  const [was, setWas] = useState<"copied" | "failed">();
  const copy = async (): Promise<void> => {
    try {
      await navigator.clipboard.writeText(text);
      setWas("copied");
    } catch {
      setWas("failed");
    }
  };
  const told = was === "copied" ? "Copied" : was === "failed" ? "Couldn’t copy: select it instead" : "";
  return (
    <>
      {sign
        ? <Tip words={told || named || says}><button type="button" class={`${look} sign`} data-told={told ? "" : undefined} onClick={() => void copy()}><Icon of={was === "copied" ? "tick" : "copy"} /></button></Tip>
        : <button type="button" class={look} aria-label={told ? undefined : named} data-told={told ? "" : undefined} onClick={() => void copy()}>{told || says}</button>}
      <span class="hidden" role="status">{told}</span>
    </>
  );
}

/** Words that can't be sent from here any more, given back. */
export function Unsaid({ of: { text, sure } }: { of: { text: string; sure: boolean } }) {
  if (text.trim() === "") return null;
  return (
    <section class="unsaid" aria-label={sure ? "Not sent from this window" : "Perhaps not sent"}>
      <div class="card"><p class="count">{sure ? "Not sent from this window" : "Perhaps not sent"}</p><p class="words" tabIndex={0}>{text}</p></div>
      <Copy text={text} says="Copy the words" look="more" />
    </section>
  );
}
