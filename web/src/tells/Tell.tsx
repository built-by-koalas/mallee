import { useState } from "preact/hooks";
import { Over } from "../find/Over.tsx";
import { leave, turnOn, want, wants } from "./browser.ts";
import { NEWS, type News } from "./legacy.ts";
import "./tells.css";

const SAYS: Record<News, string> = { asks: "Agent needs input", failed: "Agent stopped early", done: "Agent finished" };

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
    <Over class="tl" label="Notifications" onClose={onClose}>
      <header><h2>Notifications</h2><button type="button" class="link" onClick={onClose}>Close</button></header>
      {no ? (
        <>
          <p>{may === "none" ? "This browser doesn’t support desktop notifications." : "Notifications are blocked. Allow them in this site’s settings beside the address bar."}</p>
          <p>The tab title still shows who needs your input.</p>
        </>
      ) : may === "default" || on === undefined ? (
        <>
          <p>Get desktop alerts when an agent needs your input or stops early.</p>
          <p><button type="button" class="b pri" onClick={() => void turnOn().then((now) => { setMay(now); setOn(wants()); setAsked(true); })}>Enable notifications</button></p>
          <p role="status">{asked ? "Permission wasn’t granted. Try again to allow alerts." : ""}</p>
        </>
      ) : (
        <>
          <p>Choose when to get desktop alerts.</p>
          {NEWS.map((of) => <label key={of}>{SAYS[of]}<input type="checkbox" role="switch" checked={on.includes(of)} onChange={(e) => turn(of, e.currentTarget.checked)} /></label>)}
          <p class="tl-more">Keep Mallee open in a tab. Muted threads and threads you’re viewing stay quiet.</p>
        </>
      )}
    </Over>
  );
}
