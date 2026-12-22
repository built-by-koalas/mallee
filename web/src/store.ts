/** What the browser keeps for this page. It can be blocked: then nothing is remembered, and all else goes on. */
const store = (area: () => Storage) => ({
  get(name: string): string | undefined {
    try {
      return area().getItem(name) ?? undefined;
    } catch {
      return undefined;
    }
  },
  set(name: string, text: string): void {
    try {
      area().setItem(name, text);
    } catch {
      // (as above)
    }
  },
});
export const local = store(() => localStorage);
export const session = store(() => sessionStorage);
