// The offer after a restart: a part of wire.ts's `Calls`. The rows and every word under them are mallee's, the same as
// in the terminal (src/sub/back.rs).
export interface BackRow { name: string; agent: string; task: string; folder: string }
/** `stamp`: which list this is. An answer is to the one that was shown */
export interface Offer { stamp: string; rows: BackRow[]; notes: string[] }

export interface BackCalls {
  /** Only a look. `offer` left out: nothing is asked */
  back_look: { params: Record<string, never>; result: { offer?: Offer } };
  /** With a key. Once, wherever it is answered: another by now, `changed`, and nothing was started. `said`: of each that was started */
  back_answer: { params: { stamp: string; yes: boolean }; result: { said: string[] } };
}
