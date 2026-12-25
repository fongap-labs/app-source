export type ThemeChoice = "system" | "light" | "dark";

export const THEME_KEY = "baton.theme";
export const LOCALE_KEY = "baton.locale";

export function resolveTheme(choice: ThemeChoice, prefersDark: boolean): "light" | "dark" {
  if (choice === "light" || choice === "dark") return choice;
  return prefersDark ? "dark" : "light";
}

export function nextThemeChoice(choice: ThemeChoice): ThemeChoice {
  const order: ThemeChoice[] = ["system", "light", "dark"];
  const index = order.indexOf(choice);
  return order[(index + 1) % order.length] ?? "system";
}

export function readTheme(storage: Storage | undefined): ThemeChoice {
  try {
    const value = storage?.getItem(THEME_KEY);
    if (value === "system" || value === "light" || value === "dark") return value;
  } catch {}
  return "system";
}

export function writeTheme(storage: Storage | undefined, choice: ThemeChoice): void {
  try {
    storage?.setItem(THEME_KEY, choice);
  } catch {}
}

export function applyTheme(doc: Document, win: Window, choice: ThemeChoice): void {
  const media = win.matchMedia?.("(prefers-color-scheme: dark)");
  const prefersDark = Boolean(media?.matches);
  const resolved = resolveTheme(choice, prefersDark);
  doc.documentElement.dataset.theme = resolved;
  const themeColor = doc.querySelector<HTMLMetaElement>('meta[name="theme-color"]');
  if (themeColor) {
    const color = getComputedStyle(doc.documentElement).getPropertyValue("--baton-color-surface-muted").trim();
    if (color) themeColor.content = color;
  }
}

export function watchSystemTheme(win: Window, onSystemChange: () => void): () => void {
  const media = win.matchMedia?.("(prefers-color-scheme: dark)");
  if (!media) return () => undefined;
  const listener = () => onSystemChange();
  if (media.addEventListener) {
    media.addEventListener("change", listener);
    return () => media.removeEventListener("change", listener);
  }
  return () => undefined;
}
