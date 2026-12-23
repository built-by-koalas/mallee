import { useState } from "preact/hooks";
import { Over } from "../find/Over.tsx";
import { leave, turnOn, want, wants } from "./browser.ts";
import { NEWS, type News } from "./tells.ts";
import "./tells.css";

const SAYS: Record<News, string> = { asks: "When an agent asks", failed: "When one ended early", done: "When one is done" };

/** What the person wants to be told outside the page. Kept for this browser. */
export function Tell({ onClose }: { onClose: () => void }) {
  const [may, setMay] = useState(leave);
  const [on, setOn] = useState(wants);
  const [asked, setAsked] = useState(false);
  const turn = (of: News, to: boolean): void => {
    const all = NEWS.filter((n) => (n === of ? to : on?.includes(n)));
    want(all);
    setOn(all);
  };
  const no = may === "denied" || may === "none";
  return (
    <Over class="tl" label="Tell me on this computer" onClose={onClose}>
      <header><h2>{no ? "This browser doesn’t let mallee tell you" : "Tell me on this computer"}</h2><button type="button" class="link" onClick={onClose}>Close</button></header>
      {no ? (
        <>
          <p>{may === "none" ? "It has no notifications." : "To change that, open this page’s settings, beside the address, and allow notifications."}</p>
          <p>Until then the tab’s title says who waits for you.</p>
        </>
      ) : may === "default" || on === undefined ? (
        <>
          <p>mallee can tell you when an agent asks or ended early, while you’re elsewhere. Your browser asks you first whether it may.</p>
          <p><button type="button" class="b pri" onClick={() => void turnOn().then((now) => { setMay(now); setOn(wants()); setAsked(true); })}>Turn on</button></p>
          <p role="status">{asked ? "Your browser hasn’t said yes. Press Turn on and it asks again." : ""}</p>
        </>
      ) : (
        <>
          <p>Not while you’re looking at the thread.</p>
          {NEWS.map((of) => <label key={of}>{SAYS[of]}<input type="checkbox" role="switch" checked={on.includes(of)} onChange={(e) => turn(of, e.currentTarget.checked)} /></label>)}
          <p class="tl-more">It works while a mallee page is open somewhere, even behind others. A muted thread never tells. If nothing comes, look whether your computer holds back what this browser tells.</p>
        </>
      )}
    </Over>
  );
}
