import { Over } from "./Over.tsx";
import "./find.css";

/** Only keys that do something today: each later piece adds its own line. `switches`: agent and model can be switched here. */
const keysOf = (mac: boolean, switches: boolean): [string, [string, string][]][] => {
  const [alt, shift] = mac ? ["⌥", "⇧"] : ["Alt ", "Shift "];
  return [
    ["Anywhere", [[mac ? "⌘K" : "Ctrl K", "find a thread, a file, or words in one"], ["g i", "the Inbox"], [mac ? "⌃L" : "Ctrl L", "the Inbox, as in the terminal"], ["g u", "the usage page"], ["g n", "the next one that waits"], ["n", "write in the start page’s box"], ["? or F1", "this list"]]],
    ["In the Inbox", [["o", "mark all read"]]],
    ["In a thread", [["g r", "review the changes"], [mac ? "⌃N" : "Alt N", "Canvas or Chat"], ["Esc Esc", "stop its agent, while it works"], [".", "this thread’s menu"], ...(switches ? [[mac ? "⌃P" : "Ctrl P", "agent, model, effort"] satisfies [string, string]] : [])]],
    ["Writing", [["Enter", "send"], [`${shift}Enter`, "a new line"], [`${alt}Enter`, "send when done"]]],
    ["The menu of a thread", [["r", "rename"], ["p m h", "pin, mute, hide"], ["a", "archive"], ["x", "end its agent, asks first"], ["d", "delete, asks first"]]],
  ];
};

/** A key that is only a letter or a sign: all but those of writing. */
const isLetter = (key: string): boolean => /^(\S|g \S|\S \S \S)$/.test(key);

export function Keys({ mac, switches, letters, onLetters, onClose }: { mac: boolean; switches: boolean; letters: boolean; onLetters: (on: boolean) => void; onClose: () => void }) {
  return (
    <Over class="ks" label="Keys" onClose={onClose}>
      <header><h2>Keys</h2><button type="button" class="link" onClick={onClose}>Close</button></header>
      <div class="ks-all">
        {keysOf(mac, switches).map(([title, all]) => [title, all.filter(([key]) => letters || !isLetter(key))] as const).filter(([, keys]) => keys.length > 0).map(([title, keys]) => (
          <section key={title}><h3>{title}</h3><dl>{keys.map(([key, says]) => <div key={key}><dt><kbd>{key}</kbd></dt><dd>{says}</dd></div>)}</dl></section>
        ))}
      </div>
      {/* ponytail: it stands here until the browser has Settings */}
      <label><input type="checkbox" checked={letters} onChange={(e) => onLetters(e.currentTarget.checked)} /> One-letter keys (g, ., ?)</label>
      <p>{letters ? "They work while you aren’t writing. Turn them off if you speak to your computer." : "One-letter keys are off in this browser."}</p>
    </Over>
  );
}
