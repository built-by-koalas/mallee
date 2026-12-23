import { signs } from "../question.ts";

/** An agent's text, with a sign for each character that can't be seen. */
export function Exact({ of }: { of: string }) {
  return (
    <>
      {signs(of).map((p, i) => ("sign" in p ? <span key={i} class="q-sign" title="A character that can’t be seen">{p.sign}</span> : p.text))}
    </>
  );
}
