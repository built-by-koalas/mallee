import { Over } from "./Over.tsx";
import "./find.css";

/** Only keys that do something today: each later piece adds its own line. `switches`: agent and model can be switched here. */
const keysOf = (mac: boolean, switches: boolean): [string, [string, string][]][] => {
  const [alt, shift] = mac ? ["⌥", "⇧"] : ["Alt ", "Shift "];
  return [
    ["Anywhere", [[mac ? "⌘K" : "Ctrl K", "find a thread, or words in one"], ["g i", "the Inbox"], ["g n", "the next one that waits"], ["?", "this list"]]],
    ["In a thread", [["g r", "review the changes"], [".", "this thread’s menu"], ...(switches ? [[mac ? "⌃P" : "Ctrl P", "agent, model, effort"] satisfies [string, string]] : [])]],
    ["Writing", [["Enter", "send"], [`${shift}Enter`, "a new line"], [`${alt}Enter`, "send when done"]]],
    ["The menu of a thread", [["r", "rename"], ["p m h", "pin, mute, hide"], ["a", "archive"]]],
  ];
};

export function Keys({ mac, switches, onClose }: { mac: boolean; switches: boolean; onClose: () => void }) {
  return (
    <Over class="ks" label="Keys" onClose={onClose}>
      <header><h2>Keys</h2><button type="button" class="link" onClick={onClose}>Close</button></header>
      <div class="ks-all">
        {keysOf(mac, switches).map(([title, keys]) => (
          <section key={title}><h3>{title}</h3><dl>{keys.map(([key, says]) => <div key={key}><dt><kbd>{key}</kbd></dt><dd>{says}</dd></div>)}</dl></section>
        ))}
      </div>
      <p>Keys that are only letters work while you aren’t writing.</p>
    </Over>
  );
}
