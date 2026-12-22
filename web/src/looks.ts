// Light or dark, and whether the list shows: both stand on the page's root, where the styles look, and are kept.
import { local } from "./store.ts";

const root = document.documentElement;
const light = matchMedia("(prefers-color-scheme: light)");

/** As the computer has it, until the person chose. */
const dress = (): void => {
  const chosen = local.get("mallee-theme");
  root.dataset["theme"] = chosen === "light" || chosen === "dark" ? chosen : light.matches ? "light" : "dark";
};

export function dresses(): void {
  dress();
  light.addEventListener("change", dress);
  root.toggleAttribute("data-noside", local.get("mallee-list") === "hidden");
}

/** The other one. Where that is the computer's own, it goes along with the computer again. */
export function turnTheme(): void {
  const next = root.dataset["theme"] === "light" ? "dark" : "light";
  local.set("mallee-theme", (next === "light") === light.matches ? "" : next);
  dress();
}

/** Hides the list or shows it. The keyboard goes on at the button that takes it back. */
export function turnList(): void {
  const hidden = root.toggleAttribute("data-noside");
  local.set("mallee-list", hidden ? "hidden" : "");
  document.querySelector<HTMLElement>(hidden ? ".top .show" : ".side .hide")?.focus();
}
